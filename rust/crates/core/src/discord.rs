//! The song playing now on the user's Discord profile (the user's ask of 2026-12-22, "Discord
//! status: shows what you're playing on your profile").
//!
//! The Discord app listens on this computer (a named pipe on Windows, a Unix socket on macOS
//! and Linux, `pipes()`).  A program says which application it is (`app_id()`, registered on
//! Discord's developer site: its name is what the profile shows after "Listening to"), and then
//! what the user does with the command SET_ACTIVITY; Discord itself puts it on the profile.  No
//! sign-in, no token, and nothing goes to Discord's servers from here.  A message is a frame:
//! the opcode and the length (little-endian, 32 bits each), then JSON (`Connection`).
//!
//! `Presence` keeps the connection in a thread of its own: it looks for Discord every
//! `Timing::retry` until it runs, sends what `Presence::set()` was given last once it has stood
//! still for `Timing::settle` and at least `Timing::gap` after the last one (Discord takes five
//! updates in 20 seconds), says it again every `Timing::again` (so a Discord that was started
//! anew shows it too), and takes it away when it is dropped.
//!
//! Discord takes no picture from this computer, only an address on the web.  `cover_address()`
//! finds the album on MusicBrainz and gives the address of its cover at the Cover Art Archive,
//! after checking that there is one; what is found is kept in library.sqlite (`webinfo`'s
//! table, kind `COVER`).  Songs without one show the app's icon (`ICON`).
//!
//! Tests never talk to a real Discord: `$REALHIRES_DISCORD_PIPE` names the one pipe tried, and
//! `$REALHIRES_DISCORD_APP` the application.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::coverart::{self, CoverArtClient, CoverArtError};
use crate::json::{self, Obj, Value};
use crate::musicbrainz::MusicBrainzClient;
use crate::musiclib::Track;
use crate::webinfo::{self, Entry, InfoStore, WebError};

/// The application "Universal Music Player" on Discord's developer site.  Not a secret: every
/// program with a Discord status carries its own.
pub const APP_ID: &str = "1585024921543639144";
pub const APP_ENV: &str = "REALHIRES_DISCORD_APP";
pub const PIPE_ENV: &str = "REALHIRES_DISCORD_PIPE";
/// The app's icon, shown for a song without a cover at the Cover Art Archive.
pub const ICON: &str = "https://raw.githubusercontent.com/SU2H1/Universal-Music-Player/main/assets/icon.png";
/// The kind of the covers' addresses in the table `webinfo`.
pub const COVER: &str = "discord-cover";

/// Discord's activity type "Listening".
const LISTENING: i64 = 2;
/// The member list shows the song's title after "Listening to" (Discord's status display type
/// "details").
const SHOW_DETAILS: i64 = 2;
/// A text of an activity: 2 to 128 characters (UTF-16 units, as Discord counts).
const TEXT_MIN: usize = 2;
const TEXT_MAX: usize = 128;
/// A frame larger than this is not Discord's.
const FRAME_MAX: usize = 1024 * 1024;
/// A Discord that does not answer for this long is taken as gone (macOS and Linux).
#[cfg(unix)]
const ANSWER_TIME: Duration = Duration::from_secs(5);
/// Two starts of the same song this close are the same start.
const SAME_START_MS: i64 = 1500;

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

/// Shown in Settings when Discord turned the app away and gave no reason.
pub const NO_REASON: &str = "Discord gave no reason";
pub const FIXED_MESSAGES: [&str; 1] = [NO_REASON];

pub fn app_id() -> String {
    std::env::var(APP_ENV).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| APP_ID.into())
}

// ------------------------------------------------------- what is shown ---

/// The song shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// when it started (or would have, had it played from its beginning): Unix milliseconds
    pub started_ms: i64,
    /// 0: not known
    pub length_ms: i64,
    /// the address of its cover ("": the app's icon)
    pub cover: String,
}

impl Playing {
    /// What is shown of a song that is `position` seconds in at `now_ms`.  A song without a
    /// title tag is known only by its file name, which goes nowhere: None.
    pub fn of(t: &Track, position: f64, now_ms: i64) -> Option<Playing> {
        let title = t.title.trim();
        if title.is_empty() {
            return None;
        }
        let artist = if t.artist.trim().is_empty() { t.album_artist.trim() } else { t.artist.trim() };
        Some(Playing {
            title: title.into(),
            artist: artist.into(),
            album: t.album.trim().into(),
            started_ms: now_ms - (position.max(0.0) * 1000.0) as i64,
            length_ms: (t.duration.max(0.0) * 1000.0) as i64,
            cover: String::new(),
        })
    }

    /// The same song from the same start, give or take what a clock is off.
    pub fn same(&self, other: &Playing) -> bool {
        (self.started_ms - other.started_ms).abs() <= SAME_START_MS
            && *self == Playing { started_ms: self.started_ms, ..other.clone() }
    }
}

fn same(a: &Option<Playing>, b: &Option<Playing>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.same(b),
        (None, None) => true,
        _ => false,
    }
}

/// A text as Discord takes it: cut with "…", and a single character followed by one that is
/// not seen; None when it is empty.
fn fitted(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let units: usize = text.chars().map(char::len_utf16).sum();
    if units < TEXT_MIN {
        return Some(format!("{text}\u{200b}"));
    }
    if units <= TEXT_MAX {
        return Some(text.into());
    }
    let mut used = 1; // the "…"
    let kept: String = text
        .chars()
        .take_while(|c| {
            used += c.len_utf16();
            used <= TEXT_MAX
        })
        .collect();
    Some(format!("{}…", kept.trim_end()))
}

/// The activity as SET_ACTIVITY takes it.
pub fn activity(p: &Playing) -> Value {
    let mut times = Obj::new().put("start", p.started_ms);
    if p.length_ms > 0 {
        times.push("end", p.started_ms + p.length_ms);
    }
    let mut assets = Obj::new().put("large_image", if p.cover.is_empty() { ICON } else { p.cover.as_str() });
    if let Some(album) = fitted(&p.album) {
        assets.push("large_text", album);
    }
    let mut out = Obj::new().put("type", LISTENING).put("status_display_type", SHOW_DETAILS);
    if let Some(title) = fitted(&p.title) {
        out.push("details", title);
    }
    if let Some(artist) = fitted(&p.artist) {
        out.push("state", artist);
    }
    out.put("timestamps", times.build()).put("assets", assets.build()).build()
}

// ------------------------------------------------------ the connection ---

#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// No Discord listens on this computer.
    NotRunning,
    /// Discord turned the app away, and why.
    Refused(String),
    /// The connection ended.
    Lost(String),
    /// Discord did not take this activity.
    Answer(String),
}

fn lost(e: std::io::Error) -> Trouble {
    Trouble::Lost(e.to_string())
}

pub trait Stream: Read + Write + Send {}
impl<T: Read + Write + Send> Stream for T {}

/// Where Discord may listen: `$REALHIRES_DISCORD_PIPE`, else each of its ten names, on Linux
/// also where the Flatpak and Snap packages put them.
pub fn pipes() -> Vec<PathBuf> {
    if let Some(p) = std::env::var_os(PIPE_ENV).filter(|v| !v.is_empty()) {
        return vec![p.into()];
    }
    let names: Vec<String> = (0..10).map(|i| format!("discord-ipc-{i}")).collect();
    if cfg!(windows) {
        return names.iter().map(|n| PathBuf::from(format!(r"\\.\pipe\{n}"))).collect();
    }
    let mut folders: Vec<PathBuf> = vec![];
    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Some(v) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            folders.push(v.into());
        }
    }
    folders.push("/tmp".into());
    let mut tried = vec![];
    for name in &names {
        for folder in &folders {
            tried.push(folder.join(name));
            if cfg!(target_os = "linux") {
                for inside in ["app/com.discordapp.Discord", ".flatpak/com.discordapp.Discord/xdg-run", "snap.discord"] {
                    tried.push(folder.join(inside).join(name));
                }
            }
        }
    }
    tried
}

#[cfg(unix)]
fn connect(path: &std::path::Path) -> std::io::Result<Box<dyn Stream>> {
    let s = std::os::unix::net::UnixStream::connect(path)?;
    s.set_read_timeout(Some(ANSWER_TIME))?;
    s.set_write_timeout(Some(ANSWER_TIME))?;
    Ok(Box::new(s))
}

#[cfg(windows)]
fn connect(path: &std::path::Path) -> std::io::Result<Box<dyn Stream>> {
    use std::os::windows::fs::OpenOptionsExt;
    /// The program at the other end may learn who the user is, never act as them.
    const SECURITY_IDENTIFICATION: u32 = 0x0001_0000;
    let f = std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(path)?;
    Ok(Box::new(f))
}

/// A connection to the Discord app.
pub struct Connection {
    stream: Box<dyn Stream>,
    nonce: u64,
    /// the name of the Discord account signed in there
    pub user: String,
}

impl Connection {
    /// The first Discord that listens on this computer.
    pub fn open(app: &str) -> Result<Connection, Trouble> {
        let mut trouble = Trouble::NotRunning;
        for path in pipes() {
            let Ok(stream) = connect(&path) else { continue };
            match Connection::greet(stream, app) {
                Err(e @ Trouble::Lost(_)) => trouble = e,
                other => return other,
            }
        }
        Err(trouble)
    }

    /// Says which application this is, and waits for READY.
    pub fn greet(stream: Box<dyn Stream>, app: &str) -> Result<Connection, Trouble> {
        let mut c = Connection { stream, nonce: 0, user: String::new() };
        c.send(HANDSHAKE, &Obj::new().put("v", 1i64).put("client_id", app).build())?;
        loop {
            let v = c.receive()?;
            if v.get("evt").and_then(Value::as_str) == Some("READY") {
                let user = v.get("data").and_then(|d| d.get("user"));
                let name = |k: &str| user.and_then(|u| u.get(k)).and_then(Value::as_str).filter(|s| !s.is_empty());
                c.user = name("global_name").or_else(|| name("username")).unwrap_or_default().to_string();
                return Ok(c);
            }
        }
    }

    /// Shows `p` on the profile, or takes away what is shown.
    pub fn show(&mut self, p: Option<&Playing>) -> Result<(), Trouble> {
        self.nonce += 1;
        let nonce = self.nonce.to_string();
        let args = Obj::new().put("pid", std::process::id() as i64).put("activity", p.map_or(Value::Null, activity)).build();
        self.send(FRAME, &Obj::new().put("cmd", "SET_ACTIVITY").put("args", args).put("nonce", nonce.as_str()).build())?;
        loop {
            let v = self.receive()?;
            if v.get("nonce").and_then(Value::as_str) != Some(&nonce) {
                continue; // an event, or a late answer
            }
            if v.get("evt").and_then(Value::as_str) == Some("ERROR") {
                return Err(Trouble::Answer(message(v.get("data"))));
            }
            return Ok(());
        }
    }

    /// One frame, written at once (Windows' pipe is one of messages).
    fn send(&mut self, op: u32, v: &Value) -> Result<(), Trouble> {
        self.send_bytes(op, json::dumps(v, json::Style::DEFAULT).as_bytes())
    }

    fn send_bytes(&mut self, op: u32, body: &[u8]) -> Result<(), Trouble> {
        let mut frame = Vec::with_capacity(8 + body.len());
        frame.extend(op.to_le_bytes());
        frame.extend((body.len() as u32).to_le_bytes());
        frame.extend(body);
        self.stream.write_all(&frame).and_then(|_| self.stream.flush()).map_err(lost)
    }

    /// The next message; a ping is answered on the way.
    fn receive(&mut self) -> Result<Value, Trouble> {
        loop {
            let mut head = [0u8; 8];
            self.stream.read_exact(&mut head).map_err(lost)?;
            let op = u32::from_le_bytes(head[..4].try_into().unwrap());
            let len = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
            if len > FRAME_MAX {
                return Err(Trouble::Lost(format!("a message of {len} bytes")));
            }
            let mut body = vec![0u8; len];
            self.stream.read_exact(&mut body).map_err(lost)?;
            if op == PING {
                self.send_bytes(PONG, &body)?;
                continue;
            }
            let v = std::str::from_utf8(&body).ok().and_then(|t| json::parse(t).ok());
            match op {
                FRAME => return v.ok_or_else(|| Trouble::Lost("a message that is not JSON".into())),
                CLOSE => return Err(Trouble::Refused(message(v.as_ref()))),
                _ => {}
            }
        }
    }
}

fn message(v: Option<&Value>) -> String {
    let text = v.and_then(|v| v.get("message")).and_then(Value::as_str).unwrap_or("").trim();
    if text.is_empty() {
        NO_REASON.into()
    } else {
        text.trim_end_matches('.').into()
    }
}

// ---------------------------------------------------------- the thread ---

/// How the thread waits (the tests' are shorter).
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub settle: Duration,
    pub gap: Duration,
    pub retry: Duration,
    pub again: Duration,
    /// after Discord turned the app away
    pub refused: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            settle: Duration::from_millis(700),
            gap: Duration::from_secs(4),
            retry: Duration::from_secs(15),
            again: Duration::from_secs(30),
            refused: Duration::from_secs(300),
        }
    }
}

/// How it stands, for Settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Looking,
    NotRunning,
    /// the name of the account whose profile shows it
    Connected(String),
    Refused(String),
}

struct Inner {
    want: Option<Playing>,
    changed: Instant,
    state: State,
    quit: bool,
}

type Shared = Arc<(Mutex<Inner>, Condvar)>;

fn lock(s: &Shared) -> MutexGuard<'_, Inner> {
    s.0.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is shown on the profile, kept up by a thread; dropping it takes it away.
pub struct Presence {
    shared: Shared,
}

impl Presence {
    /// `woken` is called when `state()` changed.
    pub fn start(app: String, timing: Timing, woken: impl Fn() + Send + 'static) -> Presence {
        let shared: Shared =
            Arc::new((Mutex::new(Inner { want: None, changed: Instant::now(), state: State::Looking, quit: false }), Condvar::new()));
        let s = shared.clone();
        let started = std::thread::Builder::new().name("discord".into()).spawn(move || run(&s, &app, timing, woken));
        if let Err(e) = started {
            crate::applog::warning("discord", &format!("The thread for the Discord status could not start: {e}."));
        }
        Presence { shared }
    }

    /// What to show from now on (None: nothing plays).
    pub fn set(&self, want: Option<Playing>) {
        let mut g = lock(&self.shared);
        if !same(&g.want, &want) {
            g.want = want;
            g.changed = Instant::now();
            self.shared.1.notify_all();
        }
    }

    pub fn state(&self) -> State {
        lock(&self.shared).state.clone()
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        lock(&self.shared).quit = true;
        self.shared.1.notify_all();
    }
}

fn run(shared: &Shared, app: &str, t: Timing, woken: impl Fn()) {
    let say = |state: State| {
        let mut g = lock(shared);
        if g.state != state {
            match &state {
                State::Connected(_) => {
                    crate::applog::info("discord", "Connected to Discord.");
                }
                State::Refused(why) => {
                    crate::applog::warning("discord", &format!("Discord refused the connection: {why}."));
                }
                _ => {}
            }
            g.state = state;
            drop(g);
            woken();
        }
    };
    let mut conn: Option<Connection> = None;
    let mut next_try = Instant::now();
    // what Discord shows, and when it was told (None: nothing yet on this connection)
    let mut told: Option<(Option<Playing>, Instant)> = None;
    let mut last_send: Option<Instant> = None;
    loop {
        // wait until there is something to do
        let want = {
            let mut g = lock(shared);
            loop {
                if g.quit {
                    drop(g);
                    if let (Some(c), Some((Some(_), _))) = (conn.as_mut(), &told) {
                        let _ = c.show(None);
                    }
                    return;
                }
                let due = match (&conn, &told) {
                    (None, _) => next_try,
                    (Some(_), Some((shown, at))) if same(shown, &g.want) => *at + t.again,
                    // (nothing plays and nothing was shown: nothing to take away)
                    (Some(_), None) if g.want.is_none() => {
                        told = Some((None, Instant::now()));
                        continue;
                    }
                    (Some(_), _) => (g.changed + t.settle).max(last_send.map_or(g.changed, |l| l + t.gap)),
                };
                let now = Instant::now();
                if due <= now {
                    break g.want.clone();
                }
                g = shared.1.wait_timeout(g, due - now).unwrap_or_else(|e| e.into_inner()).0;
            }
        };
        let Some(c) = conn.as_mut() else {
            told = None;
            match Connection::open(app) {
                Ok(c) => {
                    say(State::Connected(c.user.clone()));
                    conn = Some(c);
                }
                Err(Trouble::Refused(why)) => {
                    say(State::Refused(why));
                    next_try = Instant::now() + t.refused;
                }
                Err(_) => {
                    say(State::NotRunning);
                    next_try = Instant::now() + t.retry;
                }
            }
            continue;
        };
        last_send = Some(Instant::now());
        match c.show(want.as_ref()) {
            Ok(()) => told = Some((want, Instant::now())),
            Err(Trouble::Answer(why)) => {
                // not asked again: the next song is
                crate::applog::warning("discord", &format!("Discord did not take what plays: {why}."));
                told = Some((want, Instant::now()));
            }
            Err(_) => {
                // Discord was closed, or started anew
                conn = None;
                say(State::Looking);
                next_try = Instant::now() + t.gap;
            }
        }
    }
}

// ---------------------------------------------------------- the covers ---

/// The store's key of an album's cover.
pub fn cover_key(artist: &str, album: &str) -> String {
    webinfo::album_key(artist, album, &[])
}

/// The artist an album is looked up by: the album artist, else the song's.
pub fn album_artist(t: &Track) -> &str {
    if t.album_artist.trim().is_empty() {
        t.artist.trim()
    } else {
        t.album_artist.trim()
    }
}

/// The address of the front cover of `album` by `artist` at the Cover Art Archive, None when
/// there is none; asked once and then known (`webinfo::RETRY_DAYS` later again when there was
/// none).
pub fn cover_address(
    store: Option<&InfoStore>,
    mb: &mut MusicBrainzClient,
    art: &mut CoverArtClient,
    album: &str,
    artist: &str,
) -> Result<Option<String>, WebError> {
    let key = cover_key(artist, album);
    if let Some(e) = store.and_then(|s| s.get(COVER, &key, webinfo::now())) {
        return Ok(e.found.then_some(e.url));
    }
    let mut url = None;
    if let Some(group) = webinfo::find_release_group(mb, album, artist)? {
        let there = art.has_group_front(&group.id).map_err(|e| match e {
            CoverArtError::Stopped => WebError::Stopped,
            CoverArtError::Failed(m) | CoverArtError::Busy(m) => WebError::Failed(m),
        })?;
        url = there.then(|| coverart::group_front_url(&group.id, Some(&art.server)));
    }
    if let Some(s) = store {
        let e = Entry { found: url.is_some(), url: url.clone().unwrap_or_default(), ..Entry::none(webinfo::now()) };
        s.put(COVER, &key, &e);
    }
    Ok(url)
}
