//! Scrobbling and listening-history services (2.8, issue #13 item 18; Rust app only).
//!
//! The player sends what is listened to ("scrobbles") to the services the user signs in to, and
//! shows their listening data (latest plays, top artists and songs, the play count):
//!
//! * **Last.fm** and **Libre.fm**, and any other server that speaks Last.fm's API 2.0 (GNU FM):
//!   signed requests (`api_sig`, the MD5 of the sorted parameters and the shared secret), signed
//!   in through the service's page in the browser (`auth.getToken`, the user allows the app,
//!   `auth.getSession` gives a session key that does not expire).  `track.updateNowPlaying` when
//!   a song starts, `track.scrobble` with up to 50 plays per request.  Last.fm needs the app's
//!   own API key: a build made with `UMP_LASTFM_API_KEY` and `UMP_LASTFM_SECRET` has one, and
//!   otherwise the user enters theirs (from Last.fm's API page).  Libre.fm takes any key.
//! * **ListenBrainz**, and servers that speak its API (Maloja, Koito and others): the user's
//!   token (`Authorization: Token …`), `playing_now`, `single` and `import` listens.
//! * **Pleroma**: OAuth with a code the user copies from the server's page, one
//!   `/api/v1/pleroma/scrobble` per play (the server stamps the time it gets it).  Pleroma
//!   deprecated scrobbling in 2.6 and Akkoma removed it, so a server without it is refused at
//!   sign-in.
//!
//! A play counts when the song is longer than 30 s and was heard for half its length or 4 min,
//! whichever comes first (`counts()`, the rule Last.fm and ListenBrainz ask for).  Every counted
//! play goes into a queue per account, saved in `scrobbling.json` beside `player.json`
//! (`$REALHIRES_SCROBBLING`), together with the sign-ins; the queue is sent oldest first, so
//! plays made offline arrive later in order.  Requests go one at a time with at least
//! `MIN_GAP_S` between them (`polite()`), every answer's Retry-After is honoured, and only the
//! song's tags and length are sent, never a path or file name.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::json::{self, Obj, Value};
use crate::lyrics::{urlencode, Answer, TransportError};
use crate::musiclib::Track;

pub const FILE: &str = "scrobbling.json";
pub const ENV: &str = "REALHIRES_SCROBBLING";
/// Seconds between two requests instead of `MIN_GAP_S` (the tests).
pub const GAP_ENV: &str = "REALHIRES_SCROBBLE_GAP";
pub const FORMAT: &str = "universal-music-player-scrobbling";
pub const VERSION: i64 = 1;
pub const MIN_GAP_S: f64 = 1.0;
pub const TIMEOUT_S: f64 = 30.0;
pub const MAX_ANSWER: u64 = 8 << 20;
/// A song must be longer than this to count.
pub const MIN_LENGTH_S: f64 = 30.0;
/// ... and heard for half its length, or this long.
pub const ENOUGH_S: f64 = 240.0;
/// Plays per request (Last.fm's limit; ListenBrainz takes more).
pub const BATCH: usize = 50;
/// Plays kept per account while they cannot be sent (the oldest go first).
pub const MAX_QUEUE: usize = 10_000;
/// Latest plays and top entries asked for.
pub const LIST_COUNT: usize = 50;

pub const LASTFM_API: &str = "https://ws.audioscrobbler.com/2.0/";
pub const LASTFM_AUTH: &str = "https://www.last.fm/api/auth/";
/// Where a user gets an API key and shared secret.
pub const LASTFM_KEYS_PAGE: &str = "https://www.last.fm/api/account/create";
pub const LIBREFM_API: &str = "https://libre.fm/2.0/";
pub const LIBREFM_AUTH: &str = "https://libre.fm/api/auth/";
pub const LISTENBRAINZ_API: &str = "https://api.listenbrainz.org";
/// Where a ListenBrainz user finds their token.
pub const LISTENBRAINZ_TOKEN_PAGE: &str = "https://listenbrainz.org/settings/";
/// OAuth's "show the code on the page" redirect.
pub const PLEROMA_REDIRECT: &str = "urn:ietf:wg:oauth:2.0:oob";
pub const PLEROMA_SCOPES: &str = "read write";

// Reasons the app shows (short parts of its sentences, translated with `tr_text()`).
pub const SIGN_IN_AGAIN: &str = "the service no longer accepts this sign-in; sign in again";
pub const BAD_ANSWER: &str = "the service's answer could not be read";
pub const NO_SCROBBLING: &str =
    "this server does not take scrobbles (Pleroma deprecated scrobbling in version 2.6, and Akkoma removed it)";
pub const BAD_TOKEN: &str = "the token is not valid";
pub const BAD_KEY: &str = "the API key or its shared secret is not valid";
pub const NOT_ALLOWED: &str = "access was not allowed in the browser in time; try again";
pub const BAD_ADDRESS: &str = "the address must begin with https:// or http://";
pub const NO_KEY: &str = "Last.fm needs an API key and its shared secret";
pub const NOT_PLEROMA: &str = "this address is not a Pleroma server";

/// Every fixed reason (checked for a translation by `i18n_catalog.rs`).
pub const FIXED_MESSAGES: [&str; 9] =
    [SIGN_IN_AGAIN, BAD_ANSWER, NO_SCROBBLING, BAD_TOKEN, BAD_KEY, NOT_ALLOWED, BAD_ADDRESS, NO_KEY, NOT_PLEROMA];

// ------------------------------------------------------------------ services ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    LastFm,
    LibreFm,
    /// another server with Last.fm's API 2.0 (GNU FM)
    GnuFm,
    /// ListenBrainz, or another server with its API
    ListenBrainz,
    Pleroma,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::LastFm, Kind::LibreFm, Kind::ListenBrainz, Kind::Pleroma, Kind::GnuFm];

    pub fn code(self) -> &'static str {
        match self {
            Kind::LastFm => "lastfm",
            Kind::LibreFm => "librefm",
            Kind::GnuFm => "gnufm",
            Kind::ListenBrainz => "listenbrainz",
            Kind::Pleroma => "pleroma",
        }
    }

    pub fn from_code(code: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.code() == code)
    }

    /// Last.fm's API 2.0 (Last.fm, Libre.fm, GNU FM).
    pub fn lastfm_like(self) -> bool {
        matches!(self, Kind::LastFm | Kind::LibreFm | Kind::GnuFm)
    }

    /// The API's address, when the service has a fixed one.
    pub fn default_server(self) -> &'static str {
        match self {
            Kind::LastFm => LASTFM_API,
            Kind::LibreFm => LIBREFM_API,
            Kind::ListenBrainz => LISTENBRAINZ_API,
            Kind::GnuFm | Kind::Pleroma => "",
        }
    }

    /// Whether the user types the server's address.
    pub fn asks_server(self) -> bool {
        matches!(self, Kind::GnuFm | Kind::Pleroma)
    }

    /// Whether the service has top lists and a play count (Pleroma lists only the latest).
    pub fn has_tops(self) -> bool {
        self != Kind::Pleroma
    }
}

/// The page that asks the user to allow the app, for a Last.fm-like API at `api`
/// (`https://host/2.0/` → `https://host/api/auth/`, as GNU FM has it).
pub fn auth_page_for(api: &str) -> String {
    let Some(i) = api.find("://") else { return String::new() };
    let host = crate::lyrics::netloc(api);
    format!("{}{host}/api/auth/", &api[..i + 3])
}

/// The host of a URL (lower case).
pub fn host_of(url: &str) -> String {
    crate::lyrics::hostname(url)
}

/// A server address the user typed: trimmed, http(s) only.
pub fn clean_server(text: &str) -> Result<String, &'static str> {
    let t = text.trim();
    let lower = t.to_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) || crate::lyrics::hostname(t).is_empty() {
        return Err(BAD_ADDRESS);
    }
    Ok(t.to_string())
}

/// The API key and shared secret this build carries for Last.fm, if any.
pub fn builtin_lastfm() -> Option<(String, String)> {
    let key = option_env!("UMP_LASTFM_API_KEY").unwrap_or("").trim();
    let secret = option_env!("UMP_LASTFM_SECRET").unwrap_or("").trim();
    (!key.is_empty() && !secret.is_empty()).then(|| (key.to_string(), secret.to_string()))
}

/// Whether signing in to this service needs the user's own API key.
pub fn needs_own_key(kind: Kind) -> bool {
    kind == Kind::LastFm && builtin_lastfm().is_none()
}

// ------------------------------------------------------------------ accounts ---

/// One play to send.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Scrobble {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub album_artist: String,
    /// seconds (0 = not known)
    pub duration: f64,
    pub track: i64,
    /// when it started (Unix seconds)
    pub started: i64,
}

impl Scrobble {
    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("artist", self.artist.as_str())
            .put("title", self.title.as_str())
            .put("album", self.album.as_str())
            .put("album_artist", self.album_artist.as_str())
            .put("duration", self.duration)
            .put("track", self.track)
            .put("started", self.started)
            .build()
    }

    pub fn from_json(v: &Value) -> Option<Scrobble> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let out = Scrobble {
            artist: s("artist"),
            title: s("title"),
            album: s("album"),
            album_artist: s("album_artist"),
            duration: v.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
            track: v.get("track").and_then(Value::as_i64).unwrap_or(0),
            started: v.get("started").and_then(Value::as_i64)?,
        };
        (!out.artist.is_empty() && !out.title.is_empty()).then_some(out)
    }
}

/// Whether a play counts: a song longer than 30 s heard for half its length or 4 min (a song
/// of unknown length: 4 min).
pub fn counts(duration: f64, seconds: f64) -> bool {
    if duration <= 0.0 {
        return seconds >= ENOUGH_S;
    }
    duration > MIN_LENGTH_S && seconds >= (duration / 2.0).min(ENOUGH_S)
}

/// The play of a song to send: its artist and title tags are needed (a song known only by its
/// file name is not sent).
pub fn scrobble_of(t: &Track, started: f64) -> Option<Scrobble> {
    let artist = if t.artist.trim().is_empty() { t.album_artist.trim() } else { t.artist.trim() };
    let title = t.title.trim();
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    Some(Scrobble {
        artist: artist.to_string(),
        title: title.to_string(),
        album: t.album.trim().to_string(),
        album_artist: t.album_artist.trim().to_string(),
        duration: t.duration.max(0.0),
        track: t.track.max(0),
        started: started.floor() as i64,
    })
}

/// A signed-in service.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Account {
    pub id: String,
    pub kind: Option<Kind>,
    /// the API's address (Last.fm-like: ending in /2.0/; ListenBrainz: its root; Pleroma: the server)
    pub server: String,
    /// Last.fm-like: the page that asks the user to allow the app
    pub auth_page: String,
    /// the name signed in as
    pub user: String,
    /// Pleroma: the account's id
    pub user_id: String,
    /// the user's own API key and shared secret (empty: the built-in ones)
    pub key: String,
    pub secret: String,
    /// the session key (Last.fm-like), the token (ListenBrainz), the access token (Pleroma)
    pub session: String,
    /// Pleroma: the app registered on the server
    pub client_id: String,
    pub client_secret: String,
    pub enabled: bool,
    /// the service refused the sign-in: nothing is sent until the user signs in again
    pub signed_out: bool,
    /// plays sent since the account was added
    pub sent: u64,
    pub last_sent: f64,
    /// why the last attempt failed ("" after a success)
    pub last_error: String,
    pub added: f64,
    /// plays waiting to be sent, oldest first
    pub queue: Vec<Scrobble>,
}

fn now_s() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

impl Account {
    pub fn new(kind: Kind, server: &str) -> Account {
        let server = if server.is_empty() { kind.default_server().to_string() } else { server.to_string() };
        let auth_page = match kind {
            Kind::LastFm => LASTFM_AUTH.to_string(),
            Kind::LibreFm => LIBREFM_AUTH.to_string(),
            Kind::GnuFm => auth_page_for(&server),
            _ => String::new(),
        };
        Account {
            id: crate::librarydata::new_id(),
            kind: Some(kind),
            server,
            auth_page,
            enabled: true,
            added: now_s(),
            ..Default::default()
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind.unwrap_or(Kind::ListenBrainz)
    }

    /// The service's name (Last.fm, Libre.fm, ListenBrainz, or the server's host).
    pub fn service_name(&self) -> String {
        let host = crate::lyrics::hostname(&self.server);
        match self.kind() {
            Kind::LastFm => "Last.fm".into(),
            Kind::LibreFm => "Libre.fm".into(),
            Kind::ListenBrainz if self.server.trim_end_matches('/') == LISTENBRAINZ_API => "ListenBrainz".into(),
            _ => host,
        }
    }

    /// (API key, shared secret) for a Last.fm-like service.
    pub fn keys(&self) -> (String, String) {
        if !self.key.trim().is_empty() && !self.secret.trim().is_empty() {
            return (self.key.trim().to_string(), self.secret.trim().to_string());
        }
        match self.kind() {
            Kind::LastFm => builtin_lastfm().unwrap_or_default(),
            // Libre.fm and GNU FM take any key: these name the app
            _ => (md5_hex(crate::APP_NAME.as_bytes()), md5_hex(format!("{} shared secret", crate::APP_NAME).as_bytes())),
        }
    }

    /// Whether plays can be sent now (on, signed in).
    pub fn active(&self) -> bool {
        self.enabled && !self.signed_out && !self.session.is_empty()
    }

    /// Adds a play to the queue (not twice; the oldest go beyond `MAX_QUEUE`).
    pub fn push(&mut self, s: &Scrobble) -> bool {
        if self.queue.iter().any(|q| q.started == s.started && q.title == s.title) {
            return false;
        }
        self.queue.push(s.clone());
        if self.queue.len() > MAX_QUEUE {
            let extra = self.queue.len() - MAX_QUEUE;
            self.queue.drain(..extra);
        }
        true
    }

    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("id", self.id.as_str())
            .put("kind", self.kind().code())
            .put("server", self.server.as_str())
            .put("auth_page", self.auth_page.as_str())
            .put("user", self.user.as_str())
            .put("user_id", self.user_id.as_str())
            .put("key", self.key.as_str())
            .put("secret", self.secret.as_str())
            .put("session", self.session.as_str())
            .put("client_id", self.client_id.as_str())
            .put("client_secret", self.client_secret.as_str())
            .put("enabled", self.enabled)
            .put("signed_out", self.signed_out)
            .put("sent", self.sent as i64)
            .put("last_sent", self.last_sent)
            .put("last_error", self.last_error.as_str())
            .put("added", self.added)
            .put("queue", Value::Array(self.queue.iter().map(Scrobble::to_json).collect()))
            .build()
    }

    pub fn from_json(v: &Value) -> Option<Account> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let kind = Kind::from_code(v.get("kind").and_then(Value::as_str)?)?;
        let id = s("id");
        if id.is_empty() {
            return None;
        }
        Some(Account {
            id,
            kind: Some(kind),
            server: s("server"),
            auth_page: s("auth_page"),
            user: s("user"),
            user_id: s("user_id"),
            key: s("key"),
            secret: s("secret"),
            session: s("session"),
            client_id: s("client_id"),
            client_secret: s("client_secret"),
            enabled: v.get("enabled").map(Value::truthy).unwrap_or(true),
            signed_out: v.get("signed_out").map(Value::truthy).unwrap_or(false),
            sent: v.get("sent").and_then(Value::as_i64).unwrap_or(0).max(0) as u64,
            last_sent: v.get("last_sent").and_then(Value::as_f64).unwrap_or(0.0),
            last_error: s("last_error"),
            added: v.get("added").and_then(Value::as_f64).unwrap_or(0.0),
            queue: v.get("queue").and_then(Value::as_array).map(|a| a.iter().filter_map(Scrobble::from_json).collect()).unwrap_or_default(),
        })
    }
}

/// `scrobbling.json`: the accounts with their queues.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub accounts: Vec<Account>,
}

/// Where the accounts are kept: `$REALHIRES_SCROBBLING`, else beside `player.json`.
pub fn path() -> PathBuf {
    if let Some(dir) = crate::profiles::other_dir() {
        return dir.join(FILE); // 2.24 (item 8): each profile signs in to its own services
    }
    std::env::var_os(ENV).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
        let player = crate::playerstate::default_path();
        player.parent().map(Path::to_path_buf).unwrap_or_else(crate::store::data_dir).join(FILE)
    })
}

impl Book {
    pub fn to_json(&self) -> Value {
        Obj::new()
            .put("format", FORMAT)
            .put("version", VERSION)
            .put("accounts", Value::Array(self.accounts.iter().map(Account::to_json).collect()))
            .build()
    }

    pub fn from_json(v: &Value) -> Book {
        if v.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Book::default();
        }
        let accounts = v.get("accounts").and_then(Value::as_array).map(|a| a.iter().filter_map(Account::from_json).collect()).unwrap_or_default();
        Book { accounts }
    }

    /// The file's accounts (none when it is missing or unreadable).
    pub fn load(path: &Path) -> Book {
        crate::keepfile::load(path).value().map(|v| Book::from_json(&v)).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        crate::keepfile::save(path, &json::dumps(&self.to_json(), json::Style::PRETTY))
    }

    /// Queues a play for every account that is on; returns how many took it.
    pub fn queue(&mut self, s: &Scrobble) -> usize {
        self.accounts.iter_mut().filter(|a| a.enabled && !a.session.is_empty()).map(|a| a.push(s) as usize).sum()
    }

    pub fn get(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Account> {
        self.accounts.iter_mut().find(|a| a.id == id)
    }

    /// Plays waiting in every account.
    pub fn waiting(&self) -> usize {
        self.accounts.iter().filter(|a| a.enabled).map(|a| a.queue.len()).sum()
    }
}

// ---------------------------------------------------------------------- HTTP ---

/// One request.
#[derive(Clone, Debug, Default)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

impl Request {
    fn new(method: &str, url: String) -> Request {
        Request { method: method.into(), url, headers: vec![("User-Agent".into(), crate::lyrics::user_agent())], body: None }
    }

    fn header(mut self, k: &str, v: &str) -> Request {
        self.headers.push((k.into(), v.into()));
        self
    }

    fn form(self, params: &[(String, String)]) -> Request {
        let mut r = self.header("Content-Type", "application/x-www-form-urlencoded");
        r.body = Some(urlencode(params).into_bytes());
        r
    }

    fn json(self, v: &Value) -> Request {
        let mut r = self.header("Content-Type", "application/json");
        r.body = Some(json::dumps(v, json::Style::COMPACT).into_bytes());
        r
    }

    /// The body as text (the tests look at it).
    pub fn body_text(&self) -> String {
        self.body.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
    }
}

pub type Http = Box<dyn FnMut(&Request) -> Result<Answer, TransportError> + Send>;

/// The real network.
pub fn http() -> Http {
    Box::new(|r: &Request| {
        let headers: Vec<(&str, &str)> = r.headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        crate::lyrics::http_send(&r.method, &r.url, &headers, r.body.as_deref(), TIMEOUT_S, MAX_ANSWER)
    })
}

static LAST_REQUEST: Mutex<Option<Instant>> = Mutex::new(None);

fn gap() -> Duration {
    let s = std::env::var(GAP_ENV).ok().and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(MIN_GAP_S);
    Duration::from_secs_f64(s.clamp(0.0, 60.0))
}

/// `http` with at least `MIN_GAP_S` between any two requests of the app's services.
pub fn polite(mut http: Http) -> Http {
    Box::new(move |r: &Request| {
        {
            let mut last = LAST_REQUEST.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = *last {
                let wait = gap().saturating_sub(t.elapsed());
                if !wait.is_zero() {
                    std::thread::sleep(wait);
                }
            }
            *last = Some(Instant::now());
        }
        http(r)
    })
}

/// Why a request did not work.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// try again later (no connection, the service is busy), after `wait` seconds when it said so
    Later { reason: String, wait: Option<u64> },
    /// the sign-in no longer works: sign in again
    SignIn(String),
    /// the service refused it for good
    Refused(String),
    /// sign-in: the user has not allowed the app yet
    NotYet,
}

impl Failure {
    pub fn reason(&self) -> String {
        match self {
            Failure::Later { reason, .. } | Failure::SignIn(reason) | Failure::Refused(reason) => reason.clone(),
            Failure::NotYet => NOT_ALLOWED.into(),
        }
    }
}

fn later(reason: impl Into<String>) -> Failure {
    Failure::Later { reason: reason.into(), wait: None }
}

fn from_transport(e: TransportError) -> Failure {
    match e {
        TransportError::Invalid(m) => Failure::Refused(m),
        TransportError::Certificate(m) | TransportError::Network(m) => later(m),
    }
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.trim())
}

/// Seconds to wait from Retry-After or ListenBrainz's X-RateLimit-Reset-In.
fn wait_of(headers: &[(String, String)]) -> Option<u64> {
    ["retry-after", "x-ratelimit-reset-in"].iter().find_map(|h| header(headers, h).and_then(|v| v.parse::<f64>().ok())).map(|s| s.ceil().max(1.0) as u64)
}

fn parse_body(body: &[u8]) -> Option<Value> {
    std::str::from_utf8(body).ok().and_then(|t| json::parse(t).ok())
}

/// A failure from an answer that was not a success.
fn status_failure(status: u16, headers: &[(String, String)], body: &[u8]) -> Failure {
    let message = parse_body(body)
        .and_then(|v| ["error", "message", "error_description"].iter().find_map(|k| v.get(k).and_then(Value::as_str).map(str::to_string)))
        .filter(|m| !m.trim().is_empty());
    let reason = match &message {
        Some(m) => format!("{} ({m})", crate::update::http_status(status)),
        None => crate::update::http_status(status),
    };
    match status {
        401 | 403 => Failure::SignIn(SIGN_IN_AGAIN.into()),
        429 | 500..=599 => Failure::Later { reason, wait: wait_of(headers).or(if status == 429 { Some(60) } else { None }) },
        400 | 422 => Failure::Refused(reason),
        _ => Failure::Later { reason, wait: None },
    }
}

/// Text of a value that may be a string, a number or `{"#text": …}` / `{"name": …}`.
fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(s)) => s.trim().to_string(),
        Some(Value::Int(i)) => i.to_string(),
        Some(Value::Float(f)) => format!("{}", *f as i64),
        Some(o @ Value::Object(_)) => text(o.get("#text").or_else(|| o.get("name"))),
        _ => String::new(),
    }
}

fn number(v: Option<&Value>) -> Option<u64> {
    match v {
        Some(Value::Int(i)) => Some((*i).max(0) as u64),
        Some(Value::Float(f)) => Some(f.max(0.0) as u64),
        Some(Value::Str(s)) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

/// The entries of a list that may be one object instead of an array (Last.fm's JSON).
fn items(v: Option<&Value>) -> Vec<&Value> {
    match v {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(o @ Value::Object(_)) => vec![o],
        _ => vec![],
    }
}

// ------------------------------------------------------------- Last.fm API 2.0 ---

/// MD5 (RFC 1321) as 32 hex digits: Last.fm's request signatures.
pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15,
        21,
    ];
    let k: [u32; 64] = std::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32);
    let mut h: [u32; 4] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_le_bytes());
    for chunk in msg.chunks(64) {
        let m: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]));
        let [mut a, mut b, mut c, mut d] = h;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().flat_map(|w| w.to_le_bytes()).map(|x| format!("{x:02x}")).collect()
}

/// `api_sig`: the parameters sorted by name (format and callback left out), each name followed
/// by its value, then the shared secret, MD5 in hex.
pub fn lastfm_signature(params: &[(String, String)], secret: &str) -> String {
    let mut p: Vec<&(String, String)> = params.iter().filter(|(k, _)| k != "format" && k != "callback").collect();
    p.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut s = String::new();
    for (k, v) in p {
        s.push_str(k);
        s.push_str(v);
    }
    s.push_str(secret);
    md5_hex(s.as_bytes())
}

fn lastfm_error(code: i64, message: &str) -> Failure {
    let reason = if message.trim().is_empty() { format!("error {code}") } else { format!("{} (error {code})", message.trim()) };
    match code {
        9 => Failure::SignIn(SIGN_IN_AGAIN.into()),
        10 | 13 | 26 => Failure::SignIn(BAD_KEY.into()),
        14 => Failure::NotYet,
        15 => Failure::Refused(NOT_ALLOWED.into()),
        11 | 16 => later(reason),
        29 => Failure::Later { reason, wait: Some(300) },
        _ => Failure::Refused(reason),
    }
}

fn pairs(p: &[(&str, &str)]) -> Vec<(String, String)> {
    p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// One call of a Last.fm-like API: `signed` adds api_sig, `post` sends a form.
fn lastfm_call(http: &mut Http, a: &Account, method: &str, mut params: Vec<(String, String)>, signed: bool, post: bool) -> Result<Value, Failure> {
    let (key, secret) = a.keys();
    if key.is_empty() || secret.is_empty() {
        return Err(Failure::SignIn(NO_KEY.into()));
    }
    params.push(("method".into(), method.into()));
    params.push(("api_key".into(), key));
    if signed {
        let sig = lastfm_signature(&params, &secret);
        params.push(("api_sig".into(), sig));
    }
    params.push(("format".into(), "json".into()));
    let req = if post {
        Request::new("POST", a.server.clone()).form(&params)
    } else {
        let sep = if a.server.contains('?') { '&' } else { '?' };
        Request::new("GET", format!("{}{sep}{}", a.server, urlencode(&params)))
    };
    let (status, headers, body) = http(&req).map_err(from_transport)?;
    let v = parse_body(&body);
    if let Some(code) = v.as_ref().and_then(|v| v.get("error")).and_then(|e| number(Some(e))) {
        let message = v.as_ref().map(|v| text(v.get("message"))).unwrap_or_default();
        return Err(lastfm_error(code as i64, &message));
    }
    if status != 200 {
        return Err(status_failure(status, &headers, &body));
    }
    v.ok_or_else(|| later(BAD_ANSWER))
}

/// Sign-in, first step: a token the user then allows in the browser.
pub fn lastfm_token(http: &mut Http, a: &Account) -> Result<String, Failure> {
    let v = lastfm_call(http, a, "auth.getToken", vec![], true, false)?;
    let token = text(v.get("token"));
    if token.is_empty() {
        return Err(later(BAD_ANSWER));
    }
    Ok(token)
}

/// The page where the user allows the app (opened in the browser).
pub fn lastfm_auth_url(a: &Account, token: &str) -> String {
    let (key, _) = a.keys();
    let sep = if a.auth_page.contains('?') { '&' } else { '?' };
    format!("{}{sep}{}", a.auth_page, urlencode(&pairs(&[("api_key", &key), ("token", token)])))
}

/// Sign-in, second step: (user name, session key) once the user allowed the app, else NotYet.
pub fn lastfm_session(http: &mut Http, a: &Account, token: &str) -> Result<(String, String), Failure> {
    let v = lastfm_call(http, a, "auth.getSession", pairs(&[("token", token)]), true, false)?;
    let s = v.get("session");
    let (user, key) = (text(s.and_then(|s| s.get("name"))), text(s.and_then(|s| s.get("key"))));
    if user.is_empty() || key.is_empty() {
        return Err(later(BAD_ANSWER));
    }
    Ok((user, key))
}

fn lastfm_track(s: &Scrobble, i: Option<usize>) -> Vec<(String, String)> {
    let name = |k: &str| match i {
        Some(i) => format!("{k}[{i}]"),
        None => k.to_string(),
    };
    let mut p = vec![(name("artist"), s.artist.clone()), (name("track"), s.title.clone())];
    if i.is_some() {
        p.push((name("timestamp"), s.started.to_string()));
    }
    if !s.album.is_empty() {
        p.push((name("album"), s.album.clone()));
    }
    if !s.album_artist.is_empty() && s.album_artist != s.artist {
        p.push((name("albumArtist"), s.album_artist.clone()));
    }
    if s.duration > 0.0 {
        p.push((name("duration"), (s.duration.round() as i64).to_string()));
    }
    if s.track > 0 {
        p.push((name("trackNumber"), s.track.to_string()));
    }
    p
}

// -------------------------------------------------------------- ListenBrainz ---

fn lb_url(a: &Account, path: &str) -> String {
    format!("{}{path}", a.server.trim_end_matches('/'))
}

fn lb_listen(s: &Scrobble, with_time: bool) -> Value {
    let mut info = Obj::new()
        .put("submission_client", crate::APP_NAME)
        .put("submission_client_version", crate::VERSION)
        .put("media_player", crate::APP_NAME)
        .put("media_player_version", crate::VERSION);
    if s.duration > 0.0 {
        info.push("duration_ms", (s.duration * 1000.0).round() as i64);
    }
    if s.track > 0 {
        info.push("tracknumber", s.track);
    }
    let mut meta = Obj::new().put("artist_name", s.artist.as_str()).put("track_name", s.title.as_str());
    if !s.album.is_empty() {
        meta.push("release_name", s.album.as_str());
    }
    meta.push("additional_info", info.build());
    let mut listen = Obj::new();
    if with_time {
        listen.push("listened_at", s.started);
    }
    listen.push("track_metadata", meta.build());
    listen.build()
}

fn lb_submit(http: &mut Http, a: &Account, kind: &str, listens: Vec<Value>) -> Result<(), Failure> {
    let body = Obj::new().put("listen_type", kind).put("payload", Value::Array(listens)).build();
    let auth = format!("Token {}", a.session);
    let req = Request::new("POST", lb_url(a, "/1/submit-listens")).header("Authorization", &auth).json(&body);
    let (status, headers, body) = http(&req).map_err(from_transport)?;
    if status == 200 {
        return Ok(());
    }
    Err(status_failure(status, &headers, &body))
}

/// A GET of ListenBrainz's API: the JSON, or Null when it has nothing yet (204).
fn lb_get(http: &mut Http, a: &Account, path: &str) -> Result<Value, Failure> {
    let auth = format!("Token {}", a.session);
    let req = Request::new("GET", lb_url(a, path)).header("Authorization", &auth);
    let (status, headers, body) = http(&req).map_err(from_transport)?;
    match status {
        200 => parse_body(&body).ok_or_else(|| later(BAD_ANSWER)),
        204 => Ok(Value::Null),
        404 => Err(Failure::Refused(status_failure(status, &headers, &body).reason())),
        _ => Err(status_failure(status, &headers, &body)),
    }
}

/// Sign-in: the user name the token belongs to.
pub fn listenbrainz_user(http: &mut Http, a: &Account) -> Result<String, Failure> {
    let v = match lb_get(http, a, "/1/validate-token") {
        Err(Failure::SignIn(_)) => return Err(Failure::Refused(BAD_TOKEN.into())),
        other => other?,
    };
    let user = text(v.get("user_name"));
    if v.get("valid").map(Value::truthy) != Some(true) || user.is_empty() {
        return Err(Failure::Refused(BAD_TOKEN.into()));
    }
    Ok(user)
}

// ------------------------------------------------------------------- Pleroma ---

fn pl_url(a: &Account, path: &str) -> String {
    format!("{}{path}", a.server.trim_end_matches('/'))
}

fn pl_json(http: &mut Http, req: Request) -> Result<Value, Failure> {
    let (status, headers, body) = http(&req).map_err(from_transport)?;
    if status == 200 {
        return parse_body(&body).ok_or_else(|| later(BAD_ANSWER));
    }
    if status == 404 {
        return Err(Failure::Refused(NO_SCROBBLING.into()));
    }
    Err(status_failure(status, &headers, &body))
}

/// Sign-in, first step: registers the app on the server, (client id, client secret).
pub fn pleroma_register(http: &mut Http, a: &Account) -> Result<(String, String), Failure> {
    let params = pairs(&[
        ("client_name", crate::APP_NAME),
        ("redirect_uris", PLEROMA_REDIRECT),
        ("scopes", PLEROMA_SCOPES),
        ("website", crate::PROJECT_URL),
    ]);
    let v = pl_json(http, Request::new("POST", pl_url(a, "/api/v1/apps")).form(&params)).map_err(|e| match e {
        Failure::Refused(r) if r == NO_SCROBBLING => Failure::Refused(NOT_PLEROMA.into()),
        e => e,
    })?;
    let (id, secret) = (text(v.get("client_id")), text(v.get("client_secret")));
    if id.is_empty() || secret.is_empty() {
        return Err(later(BAD_ANSWER));
    }
    Ok((id, secret))
}

/// The page where the user allows the app and gets a code to copy.
pub fn pleroma_auth_url(a: &Account) -> String {
    let q = pairs(&[("client_id", &a.client_id), ("response_type", "code"), ("redirect_uri", PLEROMA_REDIRECT), ("scope", PLEROMA_SCOPES)]);
    format!("{}?{}", pl_url(a, "/oauth/authorize"), urlencode(&q))
}

/// Sign-in, second step: the code → (access token, account id, account name); a server
/// without scrobbling is refused here.
pub fn pleroma_sign_in(http: &mut Http, a: &Account, code: &str) -> Result<(String, String, String), Failure> {
    let params = pairs(&[
        ("grant_type", "authorization_code"),
        ("code", code.trim()),
        ("client_id", &a.client_id),
        ("client_secret", &a.client_secret),
        ("redirect_uri", PLEROMA_REDIRECT),
        ("scope", PLEROMA_SCOPES),
    ]);
    let v = pl_json(http, Request::new("POST", pl_url(a, "/oauth/token")).form(&params)).map_err(|e| match e {
        Failure::Refused(_) | Failure::SignIn(_) => Failure::Refused(BAD_TOKEN.into()),
        e => e,
    })?;
    let token = text(v.get("access_token"));
    if token.is_empty() {
        return Err(Failure::Refused(BAD_TOKEN.into()));
    }
    let bearer = format!("Bearer {token}");
    let me = pl_json(http, Request::new("GET", pl_url(a, "/api/v1/accounts/verify_credentials")).header("Authorization", &bearer))?;
    let (id, name) = (text(me.get("id")), text(me.get("acct")));
    if id.is_empty() {
        return Err(later(BAD_ANSWER));
    }
    let path = format!("/api/v1/pleroma/accounts/{}/scrobbles?limit=1", crate::musicbrainz::quote_segment(&id));
    pl_json(http, Request::new("GET", pl_url(a, &path)).header("Authorization", &bearer))?;
    Ok((token, id, name))
}

// ------------------------------------------------------------------- sending ---

/// What a service did with a batch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sent {
    pub accepted: usize,
    /// plays the service chose not to keep (too old, filtered): dropped from the queue too
    pub ignored: usize,
}

/// Plays sent per request for this service.
pub fn batch_size(kind: Kind) -> usize {
    if kind == Kind::Pleroma {
        1
    } else {
        BATCH
    }
}

/// 2.38.2: how many plays the next request takes after a refusal.  A service refuses a whole
/// batch for one play it does not take, so the batch is halved until that play is found, and
/// only it is dropped (all of them were, up to `BATCH`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sieve {
    /// one of the first `within` plays of the queue is refused (0: none known)
    within: usize,
    /// single plays refused one after another, with none taken in between
    in_a_row: u32,
}

/// What to do with a refused batch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// send fewer of its plays next time
    Split,
    /// it was one play: leave it out and go on
    Drop,
    /// as `Drop`, but the service refuses everything it is sent, which may be its own trouble:
    /// wait before the next one
    DropAndWait,
}

impl Sieve {
    /// Plays for the next request, of at most `full` ones.
    pub fn size(&self, full: usize) -> usize {
        if self.within == 0 { full } else { (self.within / 2).clamp(1, full.max(1)) }
    }

    /// The service took `n` plays.
    pub fn taken(&mut self, n: usize) {
        self.within = self.within.saturating_sub(n);
        self.in_a_row = 0;
    }

    /// The service refused a request with `n` plays.
    pub fn refused(&mut self, n: usize) -> Refused {
        if n > 1 {
            self.within = n;
            return Refused::Split;
        }
        self.within = 0;
        self.in_a_row += 1;
        if self.in_a_row < 3 { Refused::Drop } else { Refused::DropAndWait }
    }
}

/// "Now playing" (Pleroma has none: Ok without a request).
pub fn now_playing(http: &mut Http, a: &Account, s: &Scrobble) -> Result<(), Failure> {
    match a.kind() {
        k if k.lastfm_like() => {
            let mut p = lastfm_track(s, None);
            p.push(("sk".into(), a.session.clone()));
            lastfm_call(http, a, "track.updateNowPlaying", p, true, true).map(|_| ())
        }
        Kind::ListenBrainz => lb_submit(http, a, "playing_now", vec![lb_listen(s, false)]),
        _ => Ok(()),
    }
}

/// Sends the first `batch_size()` plays of `batch` (the caller removes them from the queue when
/// this is Ok; when it is Refused, `Sieve` says what to do).
pub fn send(http: &mut Http, a: &Account, batch: &[Scrobble]) -> Result<Sent, Failure> {
    let batch = &batch[..batch.len().min(batch_size(a.kind()))];
    if batch.is_empty() {
        return Ok(Sent::default());
    }
    match a.kind() {
        k if k.lastfm_like() => {
            let mut p: Vec<(String, String)> = vec![];
            for (i, s) in batch.iter().enumerate() {
                p.extend(lastfm_track(s, Some(i)));
            }
            p.push(("sk".into(), a.session.clone()));
            let v = lastfm_call(http, a, "track.scrobble", p, true, true)?;
            let attr = v.get("scrobbles").and_then(|s| s.get("@attr"));
            let accepted = number(attr.and_then(|a| a.get("accepted"))).map(|n| n as usize);
            let ignored = number(attr.and_then(|a| a.get("ignored"))).map(|n| n as usize).unwrap_or(0);
            Ok(Sent { accepted: accepted.unwrap_or(batch.len().saturating_sub(ignored)), ignored })
        }
        Kind::ListenBrainz => {
            let kind = if batch.len() == 1 { "single" } else { "import" };
            lb_submit(http, a, kind, batch.iter().map(|s| lb_listen(s, true)).collect())?;
            Ok(Sent { accepted: batch.len(), ignored: 0 })
        }
        _ => {
            let s = &batch[0];
            let mut p = pairs(&[("title", &s.title), ("artist", &s.artist)]);
            if !s.album.is_empty() {
                p.push(("album".into(), s.album.clone()));
            }
            if s.duration > 0.0 {
                p.push(("length".into(), ((s.duration * 1000.0).round() as i64).to_string()));
            }
            let bearer = format!("Bearer {}", a.session);
            let req = Request::new("POST", pl_url(a, "/api/v1/pleroma/scrobble")).header("Authorization", &bearer).form(&p);
            let (status, headers, body) = http(&req).map_err(from_transport)?;
            match status {
                200 => Ok(Sent { accepted: 1, ignored: 0 }),
                404 => Err(later(NO_SCROBBLING)),
                _ => Err(status_failure(status, &headers, &body)),
            }
        }
    }
}

// ----------------------------------------------------------- listening history ---

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Period {
    Week,
    #[default]
    Month,
    Year,
    All,
}

impl Period {
    pub const ALL: [Period; 4] = [Period::Week, Period::Month, Period::Year, Period::All];

    /// The label the app shows (translated there).
    pub fn label(self) -> &'static str {
        match self {
            Period::Week => "Week",
            Period::Month => "Month",
            Period::Year => "Year",
            Period::All => "All time",
        }
    }

    fn lastfm(self) -> &'static str {
        match self {
            Period::Week => "7day",
            Period::Month => "1month",
            Period::Year => "12month",
            Period::All => "overall",
        }
    }

    fn listenbrainz(self) -> &'static str {
        match self {
            Period::Week => "week",
            Period::Month => "month",
            Period::Year => "year",
            Period::All => "all_time",
        }
    }
}

/// One play in a service's history.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Listen {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// when (Unix seconds), None while it is playing
    pub when: Option<i64>,
    pub now: bool,
}

/// One entry of a top list (an artist: `artist` is empty).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Ranked {
    pub name: String,
    pub artist: String,
    pub plays: u64,
}

/// What a service knows of the user's listening.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct History {
    /// plays in all, when the service says
    pub total: Option<u64>,
    pub recent: Vec<Listen>,
    pub artists: Vec<Ranked>,
    pub songs: Vec<Ranked>,
}

fn lastfm_history(http: &mut Http, a: &Account, period: Period) -> Result<History, Failure> {
    let n = LIST_COUNT.to_string();
    let user = pairs(&[("user", &a.user)]);
    let mut h = History::default();
    let info = lastfm_call(http, a, "user.getInfo", user.clone(), false, false)?;
    h.total = number(info.get("user").and_then(|u| u.get("playcount")));
    let mut p = user.clone();
    p.push(("limit".into(), n.clone()));
    let recent = lastfm_call(http, a, "user.getRecentTracks", p, false, false)?;
    for t in items(recent.get("recenttracks").and_then(|r| r.get("track"))) {
        let now = t.get("@attr").and_then(|x| x.get("nowplaying")).map(|x| text(Some(x)) == "true").unwrap_or(false);
        let when = t.get("date").and_then(|d| number(d.get("uts"))).map(|u| u as i64);
        h.recent.push(Listen { title: text(t.get("name")), artist: text(t.get("artist")), album: text(t.get("album")), when, now });
    }
    let mut p = user.clone();
    p.extend(pairs(&[("period", period.lastfm()), ("limit", &n)]));
    let artists = lastfm_call(http, a, "user.getTopArtists", p.clone(), false, false)?;
    for x in items(artists.get("topartists").and_then(|r| r.get("artist"))) {
        h.artists.push(Ranked { name: text(x.get("name")), artist: String::new(), plays: number(x.get("playcount")).unwrap_or(0) });
    }
    let songs = lastfm_call(http, a, "user.getTopTracks", p, false, false)?;
    for x in items(songs.get("toptracks").and_then(|r| r.get("track"))) {
        h.songs.push(Ranked { name: text(x.get("name")), artist: text(x.get("artist")), plays: number(x.get("playcount")).unwrap_or(0) });
    }
    Ok(h)
}

fn lb_history(http: &mut Http, a: &Account, period: Period) -> Result<History, Failure> {
    let user = crate::musicbrainz::quote_segment(&a.user);
    let mut h = History::default();
    let count = lb_get(http, a, &format!("/1/user/{user}/listen-count"))?;
    h.total = number(count.get("payload").and_then(|p| p.get("count")));
    let listens = lb_get(http, a, &format!("/1/user/{user}/listens?count={LIST_COUNT}"))?;
    for l in items(listens.get("payload").and_then(|p| p.get("listens"))) {
        let m = l.get("track_metadata");
        h.recent.push(Listen {
            title: text(m.and_then(|m| m.get("track_name"))),
            artist: text(m.and_then(|m| m.get("artist_name"))),
            album: text(m.and_then(|m| m.get("release_name"))),
            when: number(l.get("listened_at")).map(|u| u as i64),
            now: false,
        });
    }
    let q = format!("range={}&count={LIST_COUNT}", period.listenbrainz());
    let artists = lb_get(http, a, &format!("/1/stats/user/{user}/artists?{q}"))?;
    for x in items(artists.get("payload").and_then(|p| p.get("artists"))) {
        h.artists.push(Ranked { name: text(x.get("artist_name")), artist: String::new(), plays: number(x.get("listen_count")).unwrap_or(0) });
    }
    let songs = lb_get(http, a, &format!("/1/stats/user/{user}/recordings?{q}"))?;
    for x in items(songs.get("payload").and_then(|p| p.get("recordings"))) {
        h.songs.push(Ranked {
            name: text(x.get("track_name")),
            artist: text(x.get("artist_name")),
            plays: number(x.get("listen_count")).unwrap_or(0),
        });
    }
    Ok(h)
}

fn pleroma_history(http: &mut Http, a: &Account) -> Result<History, Failure> {
    let bearer = format!("Bearer {}", a.session);
    let path = format!("/api/v1/pleroma/accounts/{}/scrobbles?limit={LIST_COUNT}", crate::musicbrainz::quote_segment(&a.user_id));
    let v = pl_json(http, Request::new("GET", pl_url(a, &path)).header("Authorization", &bearer))?;
    let mut h = History::default();
    for s in items(Some(&v)) {
        let when = s
            .get("created_at")
            .and_then(Value::as_str)
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            .map(|d| d.timestamp());
        h.recent.push(Listen { title: text(s.get("title")), artist: text(s.get("artist")), album: text(s.get("album")), when, now: false });
    }
    Ok(h)
}

/// The user's listening history on the service: up to four requests.
pub fn history(http: &mut Http, a: &Account, period: Period) -> Result<History, Failure> {
    match a.kind() {
        k if k.lastfm_like() => lastfm_history(http, a, period),
        Kind::ListenBrainz => lb_history(http, a, period),
        _ => pleroma_history(http, a),
    }
}

/// Lower-case title and artist, to find a service's entry among the library's songs.
pub fn match_key(title: &str, artist: &str) -> (String, String) {
    (crate::textmatch::fold(title), crate::textmatch::fold(artist))
}

/// The plays of `queue` that are not in `sent` (by start time and title): for the tests.
pub fn unsent<'a>(queue: &'a [Scrobble], sent: &[Scrobble]) -> Vec<&'a Scrobble> {
    let done: HashSet<(i64, &str)> = sent.iter().map(|s| (s.started, s.title.as_str())).collect();
    queue.iter().filter(|s| !done.contains(&(s.started, s.title.as_str()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as StdMutex};

    #[test]
    fn a_refused_play_is_found_and_only_it_is_dropped_2382() {
        for (plays, bad) in [(50usize, vec![30usize]), (50, vec![0]), (50, vec![49]), (120, vec![3, 4, 77]), (1, vec![0]), (7, vec![])] {
            let mut queue: Vec<usize> = (0..plays).collect();
            let (mut sieve, mut sent, mut dropped, mut requests) = (Sieve::default(), vec![], vec![], 0);
            while !queue.is_empty() {
                requests += 1;
                assert!(requests < 100);
                let n = queue.len().min(sieve.size(BATCH));
                if queue[..n].iter().any(|p| bad.contains(p)) {
                    match sieve.refused(n) {
                        Refused::Split => assert!(n > 1),
                        _ => dropped.push(queue.remove(0)),
                    }
                } else {
                    sieve.taken(n);
                    sent.extend(queue.drain(..n));
                }
            }
            assert_eq!(dropped, bad);
            assert_eq!(sent, (0..plays).filter(|p| !bad.contains(p)).collect::<Vec<_>>(), "in order, each once");
            assert!(requests <= 3 + 11 * bad.len() + plays / BATCH, "{requests} requests for {plays} plays, {bad:?} refused");
        }
        // a service that refuses everything is left alone from the third play on
        let mut sieve = Sieve::default();
        assert_eq!([(); 4].map(|_| sieve.refused(1)), [Refused::Drop, Refused::Drop, Refused::DropAndWait, Refused::DropAndWait]);
        sieve.taken(1);
        assert_eq!(sieve.refused(1), Refused::Drop);
    }

    #[test]
    fn md5_and_last_fm_signatures() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex(b"The quick brown fox jumps over the lazy dog"), "9e107d9d372bb6826bd81d3542a419d6");
        assert_eq!(
            md5_hex(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890"),
            "57edf4a22be3c955ac49da2e2107b67a"
        );
        // sorted by name, format left out, the secret last
        let p = pairs(&[("method", "auth.getSession"), ("api_key", "k"), ("token", "t"), ("format", "json")]);
        assert_eq!(lastfm_signature(&p, "s"), md5_hex(b"api_keykmethodauth.getSessiontokents"));
        // names compare by bytes: "artist[10]" before "artist[1]x"? ([ = 0x5B, digits below it)
        let p = pairs(&[("track[0]", "b"), ("artist[0]", "a"), ("artist", "c")]);
        assert_eq!(lastfm_signature(&p, ""), md5_hex(b"artistcartist[0]atrack[0]b"));
    }

    #[test]
    fn what_counts_as_a_play() {
        assert!(!counts(30.0, 30.0), "a song of 30 s or less never counts");
        assert!(counts(31.0, 15.5));
        assert!(!counts(200.0, 99.0));
        assert!(counts(200.0, 100.0));
        assert!(counts(1200.0, 240.0), "4 minutes are enough for a long song");
        assert!(!counts(1200.0, 239.0));
        assert!(!counts(0.0, 200.0) && counts(0.0, 240.0), "a song of unknown length needs 4 minutes");
        let mut t = Track { title: "Song".into(), artist: "".into(), album_artist: "Band".into(), album: "LP".into(), duration: 200.4, track: 3, ..Default::default() };
        let s = scrobble_of(&t, 1_700_000_000.7).unwrap();
        assert_eq!((s.artist.as_str(), s.started, s.track), ("Band", 1_700_000_000, 3));
        t.title.clear();
        assert!(scrobble_of(&t, 1.0).is_none(), "a song without a title tag is not sent");
    }

    #[test]
    fn accounts_and_queues_are_kept() {
        let tmp = std::env::temp_dir().join(format!("ump-scrobble-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let path = tmp.join(FILE);
        let mut book = Book::default();
        let mut a = Account::new(Kind::LastFm, "");
        assert_eq!((a.server.as_str(), a.auth_page.as_str()), (LASTFM_API, LASTFM_AUTH));
        a.session = "sk".into();
        a.user = "me".into();
        let mut b = Account::new(Kind::GnuFm, "https://fm.example.org/2.0/");
        assert_eq!(b.auth_page, "https://fm.example.org/api/auth/");
        b.session = "sk2".into();
        b.enabled = false;
        let c = Account::new(Kind::ListenBrainz, "");
        assert_eq!(c.service_name(), "ListenBrainz");
        assert_eq!(b.service_name(), "fm.example.org");
        book.accounts = vec![a, b, c];
        let s = Scrobble { artist: "A".into(), title: "T".into(), started: 10, ..Default::default() };
        assert_eq!(book.queue(&s), 1, "only the account that is on and signed in takes it");
        assert_eq!(book.queue(&s), 0, "never twice");
        book.save(&path).unwrap();
        let back = Book::load(&path);
        assert_eq!(back, book);
        assert_eq!(back.accounts[0].queue, vec![s]);
        let mut a = back.accounts[0].clone();
        for i in 0..(MAX_QUEUE as i64 + 5) {
            a.push(&Scrobble { artist: "A".into(), title: "T".into(), started: 100 + i, ..Default::default() });
        }
        assert_eq!(a.queue.len(), MAX_QUEUE);
        assert_eq!(a.queue[0].started, 105, "the oldest go first");
        assert_eq!(Book::from_json(&json::parse("{\"format\": \"other\"}").unwrap()), Book::default());
        assert_eq!(clean_server(" https://x.org/2.0/ "), Ok("https://x.org/2.0/".to_string()));
        assert_eq!(clean_server("ftp://x.org"), Err(BAD_ADDRESS));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    type Log = Arc<StdMutex<Vec<Request>>>;

    /// A fake network: answers by (method, URL part), and records every request.
    fn fake(log: Log, answers: Vec<(&'static str, &'static str, u16, &'static str)>) -> Http {
        Box::new(move |r: &Request| {
            log.lock().unwrap().push(r.clone());
            let all = format!("{} {}", r.url, r.body_text());
            for (method, part, status, body) in &answers {
                if r.method == *method && all.contains(part) {
                    return Ok((*status, vec![("retry-after".into(), "7".into())], body.as_bytes().to_vec()));
                }
            }
            Ok((404, vec![], b"{}".to_vec()))
        })
    }

    fn form(r: &Request) -> Vec<(String, String)> {
        let text = if r.method == "GET" { r.url.split_once('?').map(|x| x.1.to_string()).unwrap_or_default() } else { r.body_text() };
        text.split('&')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| {
                let dec = |s: &str| {
                    let b = s.as_bytes();
                    let mut out = vec![];
                    let mut i = 0;
                    while i < b.len() {
                        match b[i] {
                            b'%' if i + 2 < b.len() => {
                                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                                i += 3;
                            }
                            b'+' => {
                                out.push(b' ');
                                i += 1;
                            }
                            c => {
                                out.push(c);
                                i += 1;
                            }
                        }
                    }
                    String::from_utf8(out).unwrap()
                };
                (dec(k), dec(v))
            })
            .collect()
    }

    #[test]
    fn last_fm_sign_in_now_playing_scrobbles_and_history() {
        let log: Log = Arc::default();
        let mut http = fake(
            log.clone(),
            vec![
                ("GET", "method=auth.getToken", 200, r#"{"token": "tok"}"#),
                ("GET", "method=auth.getSession", 200, r#"{"session": {"name": "me", "key": "SK", "subscriber": 0}}"#),
                ("POST", "method=track.updateNowPlaying", 200, r#"{"nowplaying": {}}"#),
                ("POST", "method=track.scrobble", 200, r#"{"scrobbles": {"scrobble": [], "@attr": {"accepted": 1, "ignored": 1}}}"#),
                ("GET", "method=user.getInfo", 200, r#"{"user": {"name": "me", "playcount": "1234"}}"#),
                (
                    "GET",
                    "method=user.getRecentTracks",
                    200,
                    r##"{"recenttracks": {"track": [{"artist": {"#text": "Now Band"}, "name": "Live", "album": {"#text": ""}, "@attr": {"nowplaying": "true"}}, {"artist": {"#text": "Band"}, "name": "Song", "album": {"#text": "LP"}, "date": {"uts": "1700000000", "#text": "x"}}]}}"##,
                ),
                ("GET", "method=user.getTopArtists", 200, r#"{"topartists": {"artist": {"name": "Band", "playcount": "40"}}}"#),
                ("GET", "method=user.getTopTracks", 200, r#"{"toptracks": {"track": [{"name": "Song", "playcount": "9", "artist": {"name": "Band"}}]}}"#),
            ],
        );
        let mut a = Account::new(Kind::GnuFm, "https://fm.example.org/2.0/");
        let token = lastfm_token(&mut http, &a).unwrap();
        let url = lastfm_auth_url(&a, &token);
        assert!(url.starts_with("https://fm.example.org/api/auth/?api_key=") && url.ends_with("&token=tok"), "{url}");
        let (user, sk) = lastfm_session(&mut http, &a, &token).unwrap();
        a.user = user;
        a.session = sk;
        let (key, secret) = a.keys();
        {
            let l = log.lock().unwrap();
            let p = form(&l[1]);
            let get = |k: &str| p.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap();
            assert_eq!(get("api_key"), key);
            let unsigned: Vec<(String, String)> = p.iter().filter(|(k, _)| k != "api_sig").cloned().collect();
            assert_eq!(get("api_sig"), lastfm_signature(&unsigned, &secret), "every signed call carries the right api_sig");
            assert!(l.iter().all(|r| r.headers.iter().any(|(k, v)| k == "User-Agent" && v.contains("Universal Music Player"))));
        }
        let s = Scrobble { artist: "Band".into(), title: "Song".into(), album: "LP".into(), album_artist: "Band".into(), duration: 201.0, track: 2, started: 1_700_000_000 };
        now_playing(&mut http, &a, &s).unwrap();
        let two = vec![s.clone(), Scrobble { started: 1_700_000_300, title: "Other".into(), ..s.clone() }];
        assert_eq!(send(&mut http, &a, &two).unwrap(), Sent { accepted: 1, ignored: 1 });
        {
            let l = log.lock().unwrap();
            let p = form(l.last().unwrap());
            let has = |k: &str, v: &str| p.iter().any(|(n, x)| n == k && x == v);
            assert!(has("artist[0]", "Band") && has("track[1]", "Other") && has("timestamp[1]", "1700000300") && has("sk", "SK"));
            assert!(has("duration[0]", "201") && has("trackNumber[0]", "2") && has("album[0]", "LP"));
            assert!(!p.iter().any(|(n, _)| n == "albumArtist[0]"), "the album artist is sent only when it differs");
        }
        let h = history(&mut http, &a, Period::Year).unwrap();
        assert_eq!(h.total, Some(1234));
        assert_eq!(h.recent.len(), 2);
        assert!(h.recent[0].now && h.recent[0].when.is_none());
        assert_eq!((h.recent[1].artist.as_str(), h.recent[1].when), ("Band", Some(1_700_000_000)));
        assert_eq!(h.artists, vec![Ranked { name: "Band".into(), artist: String::new(), plays: 40 }], "one entry comes as an object");
        assert_eq!(h.songs[0].artist, "Band");
        assert!(log.lock().unwrap().iter().any(|r| r.url.contains("period=12month")));
    }

    #[test]
    fn last_fm_errors() {
        let log: Log = Arc::default();
        let a = Account { session: "SK".into(), ..Account::new(Kind::LibreFm, "") };
        let s = Scrobble { artist: "A".into(), title: "T".into(), started: 1, ..Default::default() };
        let answer = |status: u16, body: &'static str| {
            let mut http = fake(log.clone(), vec![("POST", "track.scrobble", status, body)]);
            send(&mut http, &a, std::slice::from_ref(&s))
        };
        assert_eq!(answer(403, r#"{"error": 9, "message": "Invalid session key"}"#), Err(Failure::SignIn(SIGN_IN_AGAIN.into())));
        assert_eq!(answer(200, r#"{"error": 11, "message": "Service Offline"}"#), Err(Failure::Later { reason: "Service Offline (error 11)".into(), wait: None }));
        assert!(matches!(answer(200, r#"{"error": 29, "message": "Rate limit"}"#), Err(Failure::Later { wait: Some(300), .. })));
        assert!(matches!(answer(200, r#"{"error": 6, "message": "Invalid parameters"}"#), Err(Failure::Refused(_))));
        assert!(matches!(answer(503, "busy"), Err(Failure::Later { wait: Some(7), .. })), "Retry-After is honoured");
        assert!(matches!(answer(200, "not json"), Err(Failure::Later { .. })));
        let mut http = fake(log.clone(), vec![("GET", "auth.getSession", 200, r#"{"error": 14, "message": "Unauthorized Token"}"#)]);
        assert_eq!(lastfm_session(&mut http, &a, "t"), Err(Failure::NotYet), "not allowed yet: the app asks again");
        // Last.fm without a key of the build or the user's
        if builtin_lastfm().is_none() {
            let lf = Account::new(Kind::LastFm, "");
            assert_eq!(lastfm_token(&mut http, &lf), Err(Failure::SignIn(NO_KEY.into())));
            assert!(needs_own_key(Kind::LastFm));
            let own = Account { key: "k".into(), secret: "s".into(), ..lf };
            assert_eq!(own.keys(), ("k".to_string(), "s".to_string()));
        }
        assert!(!needs_own_key(Kind::LibreFm));
        assert_eq!(a.keys().0.len(), 32);
    }

    #[test]
    fn listenbrainz_sign_in_listens_and_history() {
        let log: Log = Arc::default();
        let mut http = fake(
            log.clone(),
            vec![
                ("GET", "/1/validate-token", 200, r#"{"code": 200, "message": "Token valid.", "valid": true, "user_name": "lb user"}"#),
                ("POST", "/1/submit-listens", 200, r#"{"status": "ok"}"#),
                ("GET", "/listen-count", 200, r#"{"payload": {"count": 77}}"#),
                ("GET", "/listens?count=50", 200, r#"{"payload": {"count": 1, "listens": [{"listened_at": 1700000000, "track_metadata": {"artist_name": "Band", "track_name": "Song", "release_name": "LP"}}]}}"#),
                ("GET", "/artists?range=all_time", 204, ""),
                ("GET", "/recordings?range=all_time", 200, r#"{"payload": {"recordings": [{"track_name": "Song", "artist_name": "Band", "listen_count": 5}]}}"#),
            ],
        );
        let mut a = Account::new(Kind::ListenBrainz, "http://127.0.0.1:9/apis/listenbrainz/");
        a.session = "TOKEN".into();
        a.user = listenbrainz_user(&mut http, &a).unwrap();
        assert_eq!(a.user, "lb user");
        let s = Scrobble { artist: "Band".into(), title: "Song".into(), album: "LP".into(), duration: 200.5, track: 1, started: 1_700_000_000, ..Default::default() };
        now_playing(&mut http, &a, &s).unwrap();
        send(&mut http, &a, &[s.clone()]).unwrap();
        send(&mut http, &a, &[s.clone(), Scrobble { started: 1_700_000_500, ..s.clone() }]).unwrap();
        {
            let l = log.lock().unwrap();
            assert!(l.iter().all(|r| r.headers.iter().any(|(k, v)| k == "Authorization" && v == "Token TOKEN")));
            assert_eq!(l[1].url, "http://127.0.0.1:9/apis/listenbrainz/1/submit-listens");
            let body = |i: usize| json::parse(&l[i].body_text()).unwrap();
            let playing = body(1);
            assert_eq!(playing.get("listen_type").and_then(Value::as_str), Some("playing_now"));
            let first = &playing.get("payload").unwrap().as_array().unwrap()[0];
            assert!(first.get("listened_at").is_none(), "playing_now has no time");
            let single = body(2);
            assert_eq!(single.get("listen_type").and_then(Value::as_str), Some("single"));
            let listen = &single.get("payload").unwrap().as_array().unwrap()[0];
            assert_eq!(listen.get("listened_at").and_then(Value::as_i64), Some(1_700_000_000));
            let info = listen.get("track_metadata").and_then(|m| m.get("additional_info")).unwrap();
            assert_eq!(info.get("duration_ms").and_then(Value::as_i64), Some(200_500));
            assert_eq!(info.get("submission_client").and_then(Value::as_str), Some("Universal Music Player"));
            assert_eq!(body(3).get("listen_type").and_then(Value::as_str), Some("import"));
        }
        let h = history(&mut http, &a, Period::All).unwrap();
        assert_eq!(h.total, Some(77));
        assert_eq!(h.recent[0].album, "LP");
        assert!(h.artists.is_empty(), "no statistics yet (204)");
        assert_eq!(h.songs[0].plays, 5);
        assert!(log.lock().unwrap().iter().any(|r| r.url.contains("/1/user/lb%20user/listen-count")));
        let mut bad = fake(log.clone(), vec![("GET", "/1/validate-token", 200, r#"{"valid": false}"#), ("POST", "/1/submit-listens", 401, "{}")]);
        assert_eq!(listenbrainz_user(&mut bad, &a), Err(Failure::Refused(BAD_TOKEN.into())));
        assert_eq!(send(&mut bad, &a, &[s.clone()]), Err(Failure::SignIn(SIGN_IN_AGAIN.into())));
        let mut busy = fake(log, vec![("POST", "/1/submit-listens", 429, "{}")]);
        assert!(matches!(send(&mut busy, &a, &[s]), Err(Failure::Later { wait: Some(7), .. })));
    }

    #[test]
    fn pleroma_sign_in_scrobbles_and_history() {
        let log: Log = Arc::default();
        let mut http = fake(
            log.clone(),
            vec![
                ("POST", "/api/v1/apps", 200, r#"{"client_id": "CID", "client_secret": "CS"}"#),
                ("POST", "/oauth/token", 200, r#"{"access_token": "AT", "token_type": "Bearer"}"#),
                ("GET", "/api/v1/accounts/verify_credentials", 200, r#"{"id": "A1", "acct": "me"}"#),
                ("GET", "/scrobbles?limit=1", 200, "[]"),
                ("POST", "/api/v1/pleroma/scrobble", 200, r#"{"id": "1"}"#),
                ("GET", "/scrobbles?limit=50", 200, r#"[{"id": "1", "title": "Song", "artist": "Band", "album": "LP", "length": 1000, "created_at": "2026-12-08T09:00:00.000Z"}]"#),
            ],
        );
        let mut a = Account::new(Kind::Pleroma, "https://social.example.org/");
        let (id, secret) = pleroma_register(&mut http, &a).unwrap();
        a.client_id = id;
        a.client_secret = secret;
        let url = pleroma_auth_url(&a);
        assert!(url.starts_with("https://social.example.org/oauth/authorize?client_id=CID&response_type=code&redirect_uri=urn%3Aietf"), "{url}");
        let (token, uid, name) = pleroma_sign_in(&mut http, &a, " CODE ").unwrap();
        assert_eq!((token.as_str(), uid.as_str(), name.as_str()), ("AT", "A1", "me"));
        a.session = token;
        a.user_id = uid;
        let s = Scrobble { artist: "Band".into(), title: "Song".into(), album: "LP".into(), duration: 61.0, started: 5, ..Default::default() };
        now_playing(&mut http, &a, &s).unwrap();
        let n = log.lock().unwrap().len();
        assert_eq!(n, 4, "Pleroma has no now playing");
        assert_eq!(send(&mut http, &a, &[s.clone(), s.clone()]).unwrap().accepted, 1, "one play per request");
        {
            let l = log.lock().unwrap();
            let p = form(l.last().unwrap());
            assert!(p.contains(&("length".to_string(), "61000".to_string())) && p.contains(&("title".to_string(), "Song".to_string())));
            assert!(l.last().unwrap().headers.contains(&("Authorization".to_string(), "Bearer AT".to_string())));
            assert!(form(&l[1]).contains(&("code".to_string(), "CODE".to_string())));
        }
        let h = history(&mut http, &a, Period::Month).unwrap();
        assert_eq!(h.recent[0].when, Some(chrono::DateTime::parse_from_rfc3339("2026-12-08T09:00:00Z").unwrap().timestamp()));
        assert_eq!(h.total, None);
        // a server without scrobbling (Akkoma, newer Pleroma) is refused at sign-in
        let mut none = fake(
            log,
            vec![
                ("POST", "/oauth/token", 200, r#"{"access_token": "AT"}"#),
                ("GET", "/api/v1/accounts/verify_credentials", 200, r#"{"id": "A1", "acct": "me"}"#),
            ],
        );
        assert_eq!(pleroma_sign_in(&mut none, &a, "CODE"), Err(Failure::Refused(NO_SCROBBLING.into())));
    }

    #[test]
    fn requests_keep_their_distance() {
        std::env::set_var(GAP_ENV, "0.2");
        let mut http = polite(Box::new(|_: &Request| Ok((200, vec![], vec![]))));
        let t = Instant::now();
        for _ in 0..3 {
            http(&Request::default()).unwrap();
        }
        assert!(t.elapsed() >= Duration::from_millis(390), "{:?}", t.elapsed());
        std::env::remove_var(GAP_ENV);
    }
}
