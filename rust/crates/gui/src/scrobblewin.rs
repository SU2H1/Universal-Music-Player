//! Scrobbling in the egui player (2.8, issue #13 item 18; the services are `realhires::scrobble`).
//!
//! * `scrobble_started()` (a song starts) queues "now playing" for every service that is on,
//!   and `scrobble_play()` (a play counts, `scrobble::counts()`) queues the play in each
//!   account's queue in `scrobbling.json`.
//! * `scrobble_tick()` runs one request at a time in a thread, in this order: a step of the
//!   sign-in window, the listening history the window asks for, "now playing", then the oldest
//!   queued plays of the first account that may send (50 per request).  A service that is busy
//!   or out of reach is asked again after 1, 2, 4 … minutes (at most an hour, or what its
//!   Retry-After says); one that refuses the sign-in waits until the user signs in again, which
//!   the foot of the sidebar says.
//! * Settings → Scrobbling lists the services (with their queues and last problem) and has
//!   **Add a Service…**: the **Add a Listening Service** window signs in through the
//!   service's page in the browser (Last.fm, Libre.fm, GNU FM), a token (ListenBrainz and
//!   servers like it) or a code from the server's page (Pleroma).
//! * **Listening History** (Your Stats, and each service in Settings) shows the service's
//!   latest plays, top artists and top songs and the play count; songs and artists of the
//!   library can be played or opened from there.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use egui::{Align2, RichText};
use realhires::i18n::tr_text;
use realhires::scrobble::{self as sc, Account, Book, Failure, History, Kind, Period, Scrobble};
use realhires::tr;

use crate::look::Palette;
use crate::player::{Page, Player};
use crate::phone::PhonePage;

/// How long a service is left alone after its first failure (doubled each time, at most
/// `BACKOFF_MAX_S`).
const BACKOFF_FIRST_S: u64 = 60;
const BACKOFF_MAX_S: u64 = 3600;
/// Signing in through the browser: how often the app asks whether it was allowed, and for how long.
const POLL_EVERY: Duration = if cfg!(test) { Duration::from_millis(100) } else { Duration::from_secs(3) };
const POLL_FOR: Duration = Duration::from_secs(300);
/// A history shown again without asking.
const HISTORY_FRESH: Duration = Duration::from_secs(600);

/// The choices of the Add window: (service, the user types the server's address, label).
pub const CHOICES: [(Kind, bool, &str); 6] = [
    (Kind::LastFm, false, "Last.fm"),
    (Kind::LibreFm, false, "Libre.fm"),
    (Kind::ListenBrainz, false, "ListenBrainz"),
    (Kind::Pleroma, true, "Pleroma"),
    (Kind::GnuFm, true, "Another server that works like Last.fm (GNU FM)"),
    (Kind::ListenBrainz, true, "Another server that works like ListenBrainz (Maloja, Koito…)"),
];

/// One request (or the few of a history), run in a thread.
enum Job {
    Send(Account, Vec<Scrobble>),
    NowPlaying(Account, Scrobble),
    History(Account, Period),
    Token(Account),
    Session(Account, String),
    LbUser(Account),
    PleromaApp(Account),
    PleromaSignIn(Account, String),
}

enum Done {
    Sent(String, Vec<Scrobble>, Result<sc::Sent, Failure>),
    NowPlaying(String, Result<(), Failure>),
    History(String, Period, Result<History, Failure>),
    Token(Result<String, Failure>),
    Session(Result<(String, String), Failure>),
    LbUser(Result<String, Failure>),
    PleromaApp(Result<(String, String), Failure>),
    PleromaSignIn(Result<(String, String, String), Failure>),
}

/// The Add a Listening Service window.
#[derive(Default)]
pub struct AddWindow {
    /// index into `CHOICES`
    pub choice: usize,
    pub server: String,
    pub own_key: bool,
    pub key: String,
    pub secret: String,
    /// ListenBrainz: the user's token
    pub token: String,
    /// Pleroma: the code the server's page shows
    pub code: String,
    /// Sign In Again: the account's id (the window then shows only that service)
    pub again: Option<String>,
    /// ... and its service's name
    pub again_name: String,
    /// the account being signed in
    draft: Option<Account>,
    lastfm_token: Option<String>,
    /// when the browser page was opened (Last.fm-like: the app asks until `POLL_FOR`)
    waiting: Option<Instant>,
    next_poll: Option<Instant>,
    /// the page opened in the browser (a link opens it again)
    pub opened: Option<String>,
    pending: Option<Job>,
    pub busy: bool,
    pub message: Option<(String, bool)>,
}

impl AddWindow {
    pub fn kind(&self) -> Kind {
        CHOICES[self.choice.min(CHOICES.len() - 1)].0
    }

    fn custom_server(&self) -> bool {
        CHOICES[self.choice.min(CHOICES.len() - 1)].1
    }

    /// Back to the start (another service was chosen, or a sign-in failed).
    fn reset(&mut self) {
        self.draft = None;
        self.lastfm_token = None;
        self.waiting = None;
        self.next_poll = None;
        self.opened = None;
        self.pending = None;
        self.busy = false;
    }

    /// Whether the window waits for the user to allow the app in the browser.
    pub fn waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// Pleroma: whether the server's page was opened and the code is asked for.
    pub fn asks_code(&self) -> bool {
        self.kind() == Kind::Pleroma && self.draft.as_ref().is_some_and(|d| !d.client_id.is_empty())
    }
}

/// The Listening History window.
#[derive(Default)]
pub struct HistoryWindow {
    pub account: String,
    pub period: Period,
    data: HashMap<(String, Period), (Instant, Result<History, Failure>)>,
    loading: Option<(String, Period)>,
    /// (folded title, folded artist) → a library song, made when an answer arrives
    songs: HashMap<(String, String), String>,
    /// where each Play button was drawn last, with its song (the tests click them)
    pub play_hits: Vec<(String, egui::Rect)>,
}

impl HistoryWindow {
    /// Whether the shown service and period have an answer (or a failure) to show.
    pub fn has_answer(&self) -> bool {
        self.data.contains_key(&(self.account.clone(), self.period))
    }

    pub fn loading(&self) -> bool {
        self.loading.is_some()
    }
}

/// The scrobbling state (`Player::scrobble`).
#[derive(Default)]
pub struct ScrobbleUi {
    pub book: Book,
    loaded: bool,
    path: PathBuf,
    running: Option<Receiver<Done>>,
    now_playing: Vec<(String, Scrobble)>,
    not_before: HashMap<String, Instant>,
    fails: HashMap<String, u32>,
    /// 2.38.2: after a refusal, how the refused play is looked for
    sieves: HashMap<String, sc::Sieve>,
    pub add: Option<AddWindow>,
    pub history: Option<HistoryWindow>,
    /// Settings: the account whose Remove asks first
    pub removing: Option<String>,
    /// a sign-in that worked, shown at the foot of the sidebar until ×
    pub note: Option<String>,
    /// × on the "sign in again" row (until the next refusal)
    pub row_hidden: bool,
    /// requests started (the tests count them)
    pub jobs_started: usize,
}

impl ScrobbleUi {
    /// The row at the foot of the sidebar: a service that wants the user to sign in again, or
    /// a sign-in that worked.
    pub fn row(&self) -> Option<String> {
        if !self.row_hidden {
            if let Some(a) = self.book.accounts.iter().find(|a| a.enabled && a.signed_out) {
                return Some(tr!("Sign in to {service} again to send your plays", service = a.service_name()));
            }
        }
        self.note.clone()
    }

    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    fn save(&self) {
        if let Err(e) = self.book.save(&self.path) {
            realhires::applog::warning("scrobbling", &format!("{} could not be saved: {e}", self.path.display()));
        }
    }
}

/// The network for the threads; in the tests only this computer can be asked, so a test
/// never reaches a real service.
fn network() -> sc::Http {
    #[cfg(test)]
    {
        let mut real = sc::http();
        sc::polite(Box::new(move |r: &sc::Request| {
            let host = sc::host_of(&r.url);
            if host != "127.0.0.1" && host != "localhost" {
                return Err(realhires::lyrics::TransportError::Invalid(format!("the tests never ask {host}")));
            }
            real(r)
        }))
    }
    #[cfg(not(test))]
    {
        sc::polite(sc::http())
    }
}

fn run(job: Job) -> Done {
    let mut http = network();
    match job {
        Job::Send(a, batch) => {
            let result = sc::send(&mut http, &a, &batch);
            let n = batch.len().min(sc::batch_size(a.kind()));
            Done::Sent(a.id, batch[..n].to_vec(), result)
        }
        Job::NowPlaying(a, s) => Done::NowPlaying(a.id.clone(), sc::now_playing(&mut http, &a, &s)),
        Job::History(a, period) => Done::History(a.id.clone(), period, sc::history(&mut http, &a, period)),
        Job::Token(a) => Done::Token(sc::lastfm_token(&mut http, &a)),
        Job::Session(a, token) => Done::Session(sc::lastfm_session(&mut http, &a, &token)),
        Job::LbUser(a) => Done::LbUser(sc::listenbrainz_user(&mut http, &a)),
        Job::PleromaApp(a) => Done::PleromaApp(sc::pleroma_register(&mut http, &a)),
        Job::PleromaSignIn(a, code) => Done::PleromaSignIn(sc::pleroma_sign_in(&mut http, &a, &code)),
    }
}

fn unix_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn reason(f: &Failure) -> String {
    tr_text(&f.reason())
}

/// A Unix time as the computer's local date and time.
fn when_text(t: i64) -> String {
    let p = realhires::stats::local_parts(t as f64);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", p.year, p.month, p.day, p.hour, p.minute)
}

impl Player {
    /// Every frame: the file at the start, the answer of the running request, the next one.
    pub fn scrobble_tick(&mut self) {
        if !self.scrobble.loaded {
            self.scrobble.loaded = true;
            self.scrobble.path = sc::path();
            self.scrobble.book = Book::load(&self.scrobble.path);
        }
        self.poll_scrobble();
        if self.scrobble.running.is_none() {
            if let Some(job) = self.next_scrobble_job() {
                let (tx, rx) = channel();
                let ctx = self.ctx.clone();
                self.scrobble.jobs_started += 1;
                std::thread::spawn(move || {
                    let _ = tx.send(run(job));
                    ctx.request_repaint();
                });
                self.scrobble.running = Some(rx);
            }
        }
        // the next send after a pause, the next look at the browser's sign-in
        let now = Instant::now();
        let ui = &mut self.scrobble;
        ui.not_before.retain(|_, t| *t > now);
        let book = &ui.book;
        let mut wake: Option<Instant> =
            ui.not_before.iter().filter(|(id, _)| book.get(id).is_some_and(|a| !a.queue.is_empty())).map(|(_, t)| *t).min();
        if let Some(t) = self.scrobble.add.as_ref().and_then(|w| w.next_poll) {
            wake = Some(wake.map_or(t, |w| w.min(t)));
        }
        if let Some(t) = wake {
            self.ctx.request_repaint_after(t.saturating_duration_since(Instant::now()).max(Duration::from_millis(50)));
        }
    }

    fn next_scrobble_job(&mut self) -> Option<Job> {
        let now = Instant::now();
        // the sign-in window's step
        if let Some(w) = self.scrobble.add.as_mut() {
            if let Some(job) = w.pending.take() {
                w.busy = true;
                return Some(job);
            }
            if let (Some(t), Some(token), Some(draft)) = (w.next_poll, &w.lastfm_token, &w.draft) {
                if now >= t && !w.busy {
                    w.next_poll = None;
                    w.busy = true;
                    return Some(Job::Session(draft.clone(), token.clone()));
                }
            }
        }
        // the history the window asks for
        if let Some(h) = self.scrobble.history.as_mut() {
            let key = (h.account.clone(), h.period);
            let fresh = h.data.get(&key).is_some_and(|(t, _)| t.elapsed() < HISTORY_FRESH);
            if !fresh && h.loading.is_none() {
                if let Some(a) = self.scrobble.book.get(&key.0).filter(|a| !a.session.is_empty()) {
                    h.loading = Some(key.clone());
                    return Some(Job::History(a.clone(), key.1));
                }
            }
        }
        if !self.scanner.cfg.scrobble {
            self.scrobble.now_playing.clear();
            return None;
        }
        let ui = &mut self.scrobble;
        let not_before = &ui.not_before;
        let ready = |a: &Account| a.active() && not_before.get(&a.id).is_none_or(|t| now >= *t);
        while !ui.now_playing.is_empty() {
            let (id, s) = ui.now_playing.remove(0);
            if let Some(a) = ui.book.get(&id).filter(|a| ready(a)) {
                return Some(Job::NowPlaying(a.clone(), s));
            }
        }
        let a = ui.book.accounts.iter().find(|a| !a.queue.is_empty() && ready(a))?;
        let full = sc::batch_size(a.kind());
        let n = a.queue.len().min(ui.sieves.get(&a.id).map_or(full, |s| s.size(full)));
        Some(Job::Send(a.clone(), a.queue[..n].to_vec()))
    }

    fn poll_scrobble(&mut self) {
        let Some(rx) = &self.scrobble.running else { return };
        let done = match rx.try_recv() {
            Ok(d) => d,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.scrobble.running = None;
                if let Some(w) = self.scrobble.add.as_mut() {
                    w.busy = false;
                }
                if let Some(h) = self.scrobble.history.as_mut() {
                    h.loading = None;
                }
                return;
            }
        };
        self.scrobble.running = None;
        match done {
            Done::Sent(id, batch, result) => self.scrobble_sent(&id, batch, result),
            Done::NowPlaying(id, Err(f @ Failure::SignIn(_))) => self.scrobble_failed(&id, f),
            Done::NowPlaying(..) => {}
            Done::History(id, period, result) => {
                if let Err(Failure::SignIn(_)) = &result {
                    self.scrobble_failed(&id, result.clone().unwrap_err());
                }
                let songs = self.library_song_keys();
                if let Some(h) = self.scrobble.history.as_mut() {
                    h.loading = None;
                    h.songs = songs;
                    h.data.insert((id, period), (Instant::now(), result));
                }
            }
            Done::Token(result) => {
                let Some(w) = self.scrobble.add.as_mut() else { return };
                w.busy = false;
                match result {
                    Ok(token) => {
                        let url = sc::lastfm_auth_url(w.draft.as_ref().unwrap(), &token);
                        w.lastfm_token = Some(token);
                        w.waiting = Some(Instant::now());
                        w.next_poll = Some(Instant::now() + POLL_EVERY);
                        w.message = match crate::web::open_url(&url) {
                            Ok(()) => None,
                            Err(e) => Some((tr!("The browser could not be opened: {why}. Open the link below yourself.", why = e), true)),
                        };
                        w.opened = Some(url);
                    }
                    Err(f) => {
                        w.reset();
                        w.message = Some((tr!("Could not sign in: {why}.", why = reason(&f)), true));
                    }
                }
            }
            Done::Session(result) => {
                let Some(w) = self.scrobble.add.as_mut() else { return };
                w.busy = false;
                match result {
                    Ok((user, session)) => {
                        let mut a = w.draft.take().unwrap();
                        a.user = user;
                        a.session = session;
                        self.signed_in(a);
                    }
                    Err(Failure::NotYet) | Err(Failure::Later { .. })
                        if w.waiting.is_some_and(|t| t.elapsed() < POLL_FOR) =>
                    {
                        w.next_poll = Some(Instant::now() + POLL_EVERY);
                    }
                    Err(f) => {
                        let f = if f == Failure::NotYet { Failure::Refused(sc::NOT_ALLOWED.into()) } else { f };
                        w.reset();
                        w.message = Some((tr!("Could not sign in: {why}.", why = reason(&f)), true));
                    }
                }
            }
            Done::LbUser(result) => {
                let Some(w) = self.scrobble.add.as_mut() else { return };
                w.busy = false;
                match result {
                    Ok(user) => {
                        let mut a = w.draft.take().unwrap();
                        a.user = user;
                        self.signed_in(a);
                    }
                    Err(f) => {
                        w.reset();
                        w.message = Some((tr!("Could not sign in: {why}.", why = reason(&f)), true));
                    }
                }
            }
            Done::PleromaApp(result) => {
                let Some(w) = self.scrobble.add.as_mut() else { return };
                w.busy = false;
                match result {
                    Ok((id, secret)) => {
                        let d = w.draft.as_mut().unwrap();
                        d.client_id = id;
                        d.client_secret = secret;
                        let url = sc::pleroma_auth_url(d);
                        w.message = match crate::web::open_url(&url) {
                            Ok(()) => None,
                            Err(e) => Some((tr!("The browser could not be opened: {why}. Open the link below yourself.", why = e), true)),
                        };
                        w.opened = Some(url);
                    }
                    Err(f) => {
                        w.reset();
                        w.message = Some((tr!("Could not sign in: {why}.", why = reason(&f)), true));
                    }
                }
            }
            Done::PleromaSignIn(result) => {
                let Some(w) = self.scrobble.add.as_mut() else { return };
                w.busy = false;
                match result {
                    Ok((token, id, name)) => {
                        let mut a = w.draft.take().unwrap();
                        a.session = token;
                        a.user_id = id;
                        a.user = name;
                        self.signed_in(a);
                    }
                    Err(f) => {
                        // the code may be mistyped: the server's page stays usable
                        w.message = Some((tr!("Could not sign in: {why}.", why = reason(&f)), true));
                        if f.reason() == sc::NO_SCROBBLING {
                            w.reset();
                        }
                    }
                }
            }
        }
    }

    /// (folded title, folded artist) of every library song.
    fn library_song_keys(&self) -> HashMap<(String, String), String> {
        let mut out = HashMap::new();
        for t in &self.lib.tracks {
            if t.title.is_empty() {
                continue;
            }
            for artist in [&t.artist, &t.album_artist] {
                if !artist.is_empty() {
                    out.entry(sc::match_key(&t.title, artist)).or_insert_with(|| t.path.clone());
                }
            }
        }
        out
    }

    fn scrobble_sent(&mut self, id: &str, batch: Vec<Scrobble>, result: Result<sc::Sent, Failure>) {
        let Some(a) = self.scrobble.book.get_mut(id) else { return };
        let service = a.service_name();
        let drop_batch = |a: &mut Account| {
            let gone: std::collections::HashSet<(i64, String)> = batch.iter().map(|s| (s.started, s.title.clone())).collect();
            a.queue.retain(|s| !gone.contains(&(s.started, s.title.clone())));
        };
        match result {
            Ok(sent) => {
                drop_batch(a);
                a.sent += sent.accepted as u64;
                a.last_sent = unix_now();
                a.last_error.clear();
                if sent.ignored > 0 {
                    realhires::applog::info(
                        "scrobbling",
                        &format!("{service} did not keep {} of {} plays (it decides which plays it keeps, for example none older than two weeks).", sent.ignored, batch.len()),
                    );
                }
                self.scrobble.fails.remove(id);
                self.scrobble.not_before.remove(id);
                if let Some(s) = self.scrobble.sieves.get_mut(id) {
                    s.taken(batch.len());
                }
            }
            Err(Failure::Refused(why)) => {
                // 2.38.2: only the play the service does not take is dropped, not all it came with
                let next = self.scrobble.sieves.entry(id.to_string()).or_default().refused(batch.len());
                if next == sc::Refused::Split {
                    realhires::applog::info("scrobbling", &format!("{service} refused {} plays together, so they are sent again in smaller parts: {why}", batch.len()));
                    return;
                }
                drop_batch(a);
                a.last_error = why.clone();
                let which = batch.first().map(|s| format!("“{}” by {}", s.title, s.artist)).unwrap_or_default();
                realhires::applog::warning("scrobbling", &format!("{service} refused the play of {which}, so it was dropped: {why}"));
                if next == sc::Refused::DropAndWait {
                    self.scrobble_failed(id, Failure::Later { reason: why, wait: None });
                    return;
                }
            }
            Err(f) => {
                self.scrobble_failed(id, f);
                return;
            }
        }
        self.scrobble.save();
    }

    /// A request that did not work: wait (Later), or sign in again.
    fn scrobble_failed(&mut self, id: &str, f: Failure) {
        let Some(a) = self.scrobble.book.get_mut(id) else { return };
        a.last_error = f.reason();
        match f {
            Failure::SignIn(why) => {
                if !a.signed_out {
                    realhires::applog::warning("scrobbling", &format!("{} no longer accepts the sign-in of {}: {why}", a.service_name(), a.user));
                }
                a.signed_out = true;
                self.scrobble.row_hidden = false;
            }
            Failure::Later { wait, .. } => {
                let n = self.scrobble.fails.entry(id.to_string()).or_insert(0);
                *n += 1;
                let backoff = (BACKOFF_FIRST_S << (*n - 1).min(10)).min(BACKOFF_MAX_S);
                let secs = wait.map(|w| w.max(1)).unwrap_or(backoff);
                self.scrobble.not_before.insert(id.to_string(), Instant::now() + Duration::from_secs(secs));
            }
            _ => {}
        }
        self.scrobble.save();
    }

    /// The sign-in worked: the account is added (or its sign-in replaced), the window closes.
    fn signed_in(&mut self, mut a: Account) {
        let again = self.scrobble.add.as_ref().and_then(|w| w.again.clone());
        let same = self.scrobble.book.accounts.iter().position(|x| {
            Some(&x.id) == again.as_ref() || (x.kind == a.kind && x.server == a.server && x.user == a.user && !x.user.is_empty())
        });
        match same {
            Some(i) => {
                let old = &mut self.scrobble.book.accounts[i];
                a.id = old.id.clone();
                a.queue = std::mem::take(&mut old.queue);
                a.sent = old.sent;
                a.last_sent = old.last_sent;
                a.added = old.added;
                a.enabled = old.enabled;
                *old = a.clone();
            }
            None => self.scrobble.book.accounts.push(a.clone()),
        }
        self.scrobble.fails.remove(&a.id);
        self.scrobble.not_before.remove(&a.id);
        self.scrobble.save();
        realhires::applog::info("scrobbling", &format!("Signed in to {} as {}.", a.service_name(), a.user));
        self.scrobble.note = Some(tr!("Signed in to {service} as {user}.", service = a.service_name(), user = a.user));
        self.scrobble.add = None;
    }

    /// A song started: "now playing" for the services that are on.
    pub fn scrobble_started(&mut self, path: &str) {
        if !self.scanner.cfg.scrobble || !self.scanner.cfg.scrobble_now_playing {
            return;
        }
        let Some(s) = self.lib.track(path).and_then(|t| sc::scrobble_of(t, unix_now())) else { return };
        let ids: Vec<String> = self.scrobble.book.accounts.iter().filter(|a| a.active() && a.kind() != Kind::Pleroma).map(|a| a.id.clone()).collect();
        for id in ids {
            self.scrobble.now_playing.retain(|(i, _)| *i != id);
            self.scrobble.now_playing.push((id, s.clone()));
        }
    }

    /// A play counted: into every account's queue (sent by `scrobble_tick()`).
    pub fn scrobble_play(&mut self, path: &str, started: f64) {
        if !self.scanner.cfg.scrobble {
            return;
        }
        let Some(s) = self.lib.track(path).and_then(|t| sc::scrobble_of(t, started)) else { return };
        if self.scrobble.book.queue(&s) > 0 {
            self.scrobble.save();
        }
    }

    pub fn open_add_service(&mut self, again: Option<String>) {
        if self.scrobble.add.as_ref().is_some_and(|w| w.busy) {
            return;
        }
        let mut w = AddWindow { again: again.clone(), ..Default::default() };
        if let Some(a) = again.as_ref().and_then(|id| self.scrobble.book.get(id)) {
            let custom = a.kind().asks_server() || (a.kind() == Kind::ListenBrainz && a.server.trim_end_matches('/') != sc::LISTENBRAINZ_API);
            w.choice = CHOICES.iter().position(|(k, c, _)| *k == a.kind() && *c == custom).unwrap_or(0);
            w.server = if custom { a.server.clone() } else { String::new() };
            w.own_key = !a.key.is_empty();
            w.key = a.key.clone();
            w.secret = a.secret.clone();
            w.again_name = a.service_name();
        }
        self.scrobble.add = Some(w);
    }

    /// The Add window's button: the first step of the chosen service's sign-in.
    fn start_sign_in(&mut self) {
        let Some(w) = self.scrobble.add.as_mut() else { return };
        w.message = None;
        let kind = w.kind();
        let server = if w.custom_server() {
            match sc::clean_server(&w.server) {
                Ok(s) => s,
                Err(why) => {
                    w.message = Some((tr!("Could not sign in: {why}.", why = tr_text(why)), true));
                    return;
                }
            }
        } else {
            String::new()
        };
        let mut a = Account::new(kind, &server);
        if kind.lastfm_like() && (w.own_key || sc::needs_own_key(kind)) {
            a.key = w.key.trim().to_string();
            a.secret = w.secret.trim().to_string();
            if a.key.is_empty() || a.secret.is_empty() {
                w.message = Some((tr!("Could not sign in: {why}.", why = tr_text(sc::NO_KEY)), true));
                return;
            }
        }
        w.reset();
        w.pending = Some(match kind {
            k if k.lastfm_like() => Job::Token(a.clone()),
            Kind::ListenBrainz => {
                if w.token.trim().is_empty() {
                    w.message = Some((tr!("Could not sign in: {why}.", why = tr_text(sc::BAD_TOKEN)), true));
                    return;
                }
                a.session = w.token.trim().to_string();
                Job::LbUser(a.clone())
            }
            _ => Job::PleromaApp(a.clone()),
        });
        w.draft = Some(a);
        w.busy = true;
    }

    fn pleroma_code(&mut self) {
        let Some(w) = self.scrobble.add.as_mut() else { return };
        let (Some(d), code) = (w.draft.clone(), w.code.trim().to_string()) else { return };
        if code.is_empty() {
            return;
        }
        w.message = None;
        w.busy = true;
        w.pending = Some(Job::PleromaSignIn(d, code));
    }

    pub fn open_listening_history(&mut self, account: Option<String>) {
        let first = self.scrobble.book.accounts.iter().find(|a| !a.session.is_empty()).map(|a| a.id.clone());
        let Some(id) = account.or(first) else { return };
        match self.scrobble.history.as_mut() {
            Some(h) => h.account = id,
            None => self.scrobble.history = Some(HistoryWindow { account: id, ..Default::default() }),
        }
    }

    fn remove_service(&mut self, id: &str) {
        if let Some(i) = self.scrobble.book.accounts.iter().position(|a| a.id == id) {
            let a = self.scrobble.book.accounts.remove(i);
            realhires::applog::info("scrobbling", &format!("{} ({}) was removed with {} plays that were not sent.", a.service_name(), a.user, a.queue.len()));
            self.scrobble.now_playing.retain(|(x, _)| x != id);
            self.scrobble.save();
            realhires::keepfile::forget_backup(&self.scrobble.path); // 2.38.1: it holds this sign-in
            if self.scrobble.history.as_ref().is_some_and(|h| h.account == id) {
                self.scrobble.history = None;
            }
        }
        self.scrobble.removing = None;
    }

    /// Settings → Scrobbling under its switches: the services, and Add a Service….
    pub fn scrobbling_settings(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        ui.add_space(12.0);
        ui.label(RichText::new(tr!("Your Services")).font(crate::look::title(15.0)).color(pal.text));
        ui.add_space(4.0);
        if self.scrobble.book.accounts.is_empty() {
            ui.label(
                RichText::new(tr!("No service yet. Add one to send the songs you listen to, and to see your listening history from it here."))
                    .color(pal.secondary),
            );
        }
        let on = self.scanner.cfg.scrobble;
        let mut act: Option<(&str, String)> = None;
        let now = Instant::now();
        for a in &self.scrobble.book.accounts {
            ui.add_space(6.0);
            ui.label(RichText::new(tr!("{service}: signed in as {user}", service = a.service_name(), user = a.user)).strong().color(pal.text));
            let waiting = a.queue.len();
            let (status, bad) = if !a.enabled {
                (tr!("Turned off: nothing is sent to it.").to_string(), false)
            } else if a.signed_out {
                (tr!("It no longer accepts the sign-in: sign in again to send your plays ({n} waiting).", n = waiting), true)
            } else if !a.last_error.is_empty() && waiting > 0 {
                let later = self.scrobble.not_before.get(&a.id).is_some_and(|t| *t > now);
                let why = tr_text(&a.last_error);
                if later {
                    (tr!("{n} plays waiting; the last try failed ({why}), so it tries again by itself later.", n = waiting, why = why), true)
                } else {
                    (tr!("{n} plays waiting; the last try failed: {why}.", n = waiting, why = why), true)
                }
            } else if waiting > 0 {
                (tr!("{n} plays waiting to be sent.", n = waiting), false)
            } else {
                (tr!("Every play is sent ({n} so far).", n = a.sent), false)
            };
            let color = if bad { crate::style::error_color(pal) } else { pal.secondary };
            ui.add(egui::Label::new(RichText::new(status).color(color)).wrap());
            if !on && a.enabled {
                ui.label(RichText::new(tr!("Sending is off above, so plays are not queued.")).color(pal.secondary));
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr!("Listening History…")).clicked() {
                    act = Some(("history", a.id.clone()));
                }
                let toggle = if a.enabled { tr!("Turn Off") } else { tr!("Turn On") };
                if ui.button(toggle).clicked() {
                    act = Some(("toggle", a.id.clone()));
                }
                if ui.button(tr!("Sign In Again…")).clicked() {
                    act = Some(("again", a.id.clone()));
                }
                if self.scrobble.removing.as_deref() == Some(a.id.as_str()) {
                    let text = if waiting > 0 {
                        tr!("Remove it? Its {n} plays that were not sent are dropped.", n = waiting)
                    } else {
                        tr!("Remove it?").to_string()
                    };
                    ui.label(RichText::new(text).color(pal.text));
                    if ui.button(tr!("Remove")).clicked() {
                        act = Some(("remove", a.id.clone()));
                    }
                    if ui.button(tr!("Keep It")).clicked() {
                        act = Some(("keep", a.id.clone()));
                    }
                } else if ui.button(tr!("Remove…")).clicked() {
                    act = Some(("ask", a.id.clone()));
                }
            });
        }
        ui.add_space(8.0);
        if ui.button(tr!("Add a Service…")).clicked() {
            self.open_add_service(None);
        }
        ui.label(
            RichText::new(tr!(
                "The sign-ins and the plays waiting to be sent are kept in scrobbling.json beside the app's other files; Export My Data leaves them out."
            ))
            .color(pal.secondary),
        );
        match act {
            Some(("history", id)) => self.open_listening_history(Some(id)),
            Some(("toggle", id)) => {
                if let Some(a) = self.scrobble.book.get_mut(&id) {
                    a.enabled = !a.enabled;
                    self.scrobble.save();
                }
            }
            Some(("again", id)) => self.open_add_service(Some(id)),
            Some(("ask", id)) => self.scrobble.removing = Some(id),
            Some(("keep", _)) => self.scrobble.removing = None,
            Some(("remove", id)) => self.remove_service(&id),
            _ => {}
        }
    }

    /// Settings → Scrobbling (a click on the row at the foot of the sidebar).
    pub fn open_scrobbling_settings(&mut self) {
        self.go(Page::Settings);
        self.settings_group = crate::pages::settings_tab_of("Scrobbling");
    }
}

/// The Add a Listening Service window.  Returns whether it is open.
pub fn add_service_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    if p.scrobble.add.is_none() {
        return false;
    }
    let mut open = true;
    let screen = ctx.content_rect();
    let (mut start, mut code, mut cancel, mut link) = (false, false, false, None);
    let busy_now = p.scrobble.busy();
    egui::Window::new(tr!("Add a Listening Service"))
        .id(egui::Id::unique("player-add-service"))
        
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .max_height(screen.height() - 40.0)
        .phone_page(ctx, &mut open, tr!("Add a Listening Service"))
        .show(ctx, |ui| {
            let width = 520.0f32.min(screen.width() - 80.0);
            ui.set_width(width);
            egui::ScrollArea::vertical().max_height(screen.height() - 140.0).show(ui, |ui| {
                let w = p.scrobble.add.as_mut().unwrap();
                let locked = w.busy || w.waiting() || w.asks_code();
                if w.again.is_none() {
                    ui.label(RichText::new(tr!("Service")).strong().color(pal.text));
                    ui.add_enabled_ui(!locked, |ui| {
                        for (i, (_, _, label)) in CHOICES.iter().enumerate() {
                            if ui.radio_value(&mut w.choice, i, tr_text(label)).changed() {
                                w.reset();
                                w.message = None;
                            }
                        }
                    });
                } else {
                    ui.label(RichText::new(tr!("Sign in to {service} again.", service = w.again_name)).color(pal.text));
                }
                ui.add_space(6.0);
                let kind = w.kind();
                ui.add_enabled_ui(!locked, |ui| {
                    if w.custom_server() {
                        let hint = match kind {
                            Kind::Pleroma => "https://social.example.org",
                            Kind::GnuFm => "https://fm.example.org/2.0/",
                            _ => "https://maloja.example.org/apis/listenbrainz",
                        };
                        ui.label(RichText::new(tr!("Server address")).color(pal.text));
                        ui.add(egui::TextEdit::singleline(&mut w.server).hint_text(hint).desired_width(width - 20.0));
                    }
                    if kind.lastfm_like() {
                        let must = sc::needs_own_key(kind);
                        if must {
                            ui.label(
                                RichText::new(tr!("This copy of the app has no Last.fm API key of its own, so Last.fm needs yours: make one on Last.fm's API page (any name and description will do) and copy its API key and shared secret here."))
                                    .color(pal.secondary),
                            );
                            if ui.link(tr!("Open Last.fm's API page")).clicked() {
                                link = Some(sc::LASTFM_KEYS_PAGE.to_string());
                            }
                        } else {
                            ui.checkbox(&mut w.own_key, tr!("Use my own API key"));
                        }
                        if must || w.own_key {
                            ui.label(RichText::new(tr!("API key")).color(pal.text));
                            ui.add(egui::TextEdit::singleline(&mut w.key).desired_width(width - 20.0));
                            ui.label(RichText::new(tr!("Shared secret")).color(pal.text));
                            ui.add(egui::TextEdit::singleline(&mut w.secret).password(true).desired_width(width - 20.0));
                        }
                        ui.label(RichText::new(tr!("Your browser opens the service's page, where you sign in and allow Universal Music Player; this window then finishes by itself.")).color(pal.secondary));
                    } else if kind == Kind::ListenBrainz {
                        ui.label(RichText::new(tr!("User token")).color(pal.text));
                        ui.add(egui::TextEdit::singleline(&mut w.token).password(true).desired_width(width - 20.0));
                        if !w.custom_server() && ui.link(tr!("Find your token on ListenBrainz")).clicked() {
                            link = Some(sc::LISTENBRAINZ_TOKEN_PAGE.to_string());
                        }
                    } else {
                        ui.label(RichText::new(tr!("Your browser opens the server's page, where you sign in and allow Universal Music Player; copy the code it shows into this window.")).color(pal.secondary));
                        ui.label(
                            RichText::new(tr!("Pleroma deprecated scrobbling in version 2.6 and Akkoma removed it, so a server that no longer takes scrobbles is refused."))
                                .color(pal.secondary),
                        );
                    }
                });
                ui.add_space(8.0);
                if w.waiting() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(tr!("Waiting for you to allow Universal Music Player in your browser…")).color(pal.text));
                    });
                }
                if w.asks_code() {
                    ui.label(RichText::new(tr!("Code from the server's page")).color(pal.text));
                    let r = ui.add_enabled(!w.busy, egui::TextEdit::singleline(&mut w.code).desired_width(width - 20.0));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        code = true;
                    }
                }
                if let Some(url) = &w.opened {
                    if ui.link(tr!("Open the sign-in page again")).on_hover_text(url).clicked() {
                        link = Some(url.clone());
                    }
                }
                if w.busy && !w.waiting() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(tr!("Asking the service…")).color(pal.secondary));
                    });
                }
                if let Some((text, bad)) = &w.message {
                    let color = if *bad { crate::style::error_color(pal) } else { pal.text };
                    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if w.asks_code() {
                        code |= crate::style::primary_button(ui, tr!("Sign In"), !w.busy && !w.code.trim().is_empty()).clicked();
                    } else if !w.waiting() {
                        let label = match kind {
                            k if k.lastfm_like() => tr!("Sign In in the Browser"),
                            Kind::Pleroma => tr!("Open the Sign-In Page"),
                            _ => tr!("Sign In"),
                        };
                        start = crate::style::primary_button(ui, label, !w.busy && !busy_now).clicked();
                    }
                    cancel = ui.button(tr!("Cancel")).clicked();
                });
            });
        });
    if start {
        p.start_sign_in();
    }
    if code {
        p.pleroma_code();
    }
    if let Some(url) = link {
        let _ = crate::web::open_url(&url);
    }
    let esc = p.confirm.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if !open || esc || cancel {
        p.scrobble.add = None; // a request still running is answered into nothing
    }
    true
}

/// The Listening History window.  Returns whether it is open.
pub fn history_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    if p.scrobble.history.is_none() {
        return false;
    }
    let mut open = true;
    let screen = ctx.content_rect();
    let mut play: Option<String> = None;
    let mut artist: Option<String> = None;
    let mut refresh = false;
    let mut hits: Vec<(String, egui::Rect)> = vec![];
    let accounts: Vec<(String, String)> = p
        .scrobble
        .book
        .accounts
        .iter()
        .filter(|a| !a.session.is_empty())
        .map(|a| (a.id.clone(), tr!("{service}: {user}", service = a.service_name(), user = a.user)))
        .collect();
    let artists_here: std::collections::HashSet<String> = p.lib.groups("artists").iter().map(|g| realhires::textmatch::fold(&crate::samenames::shown_name(&g.name))).collect();
    egui::Window::new(tr!("Listening History"))
        .id(egui::Id::unique("player-listening-history"))
        
        .collapsible(false)
        .resizable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .max_height(screen.height() - 40.0)
        .phone_page(ctx, &mut open, tr!("Listening History"))
        .show(ctx, |ui| {
            let width = 700.0f32.min(screen.width() - 80.0);
            ui.set_width(width);
            let h = p.scrobble.history.as_mut().unwrap();
            let Some(acct) = p.scrobble.book.get(&h.account).cloned() else {
                ui.label(RichText::new(tr!("This service was removed.")).color(pal.secondary));
                return;
            };
            ui.horizontal_wrapped(|ui| {
                if accounts.len() > 1 {
                    let shown = accounts.iter().find(|(id, _)| *id == h.account).map(|(_, n)| n.clone()).unwrap_or_default();
                    egui::ComboBox::from_id_salt("history-account").selected_text(shown).show_ui(ui, |ui| {
                        for (id, name) in &accounts {
                            ui.selectable_value(&mut h.account, id.clone(), name);
                        }
                    });
                } else {
                    ui.label(RichText::new(tr!("{service}: {user}", service = acct.service_name(), user = acct.user)).strong().color(pal.text));
                }
                if acct.kind().has_tops() {
                    egui::ComboBox::from_id_salt("history-period").selected_text(tr_text(h.period.label())).show_ui(ui, |ui| {
                        for pd in Period::ALL {
                            ui.selectable_value(&mut h.period, pd, tr_text(pd.label()));
                        }
                    });
                }
                refresh = ui.add_enabled(h.loading.is_none(), egui::Button::new(tr!("Refresh"))).clicked();
            });
            ui.add_space(6.0);
            let key = (h.account.clone(), h.period);
            let loading = h.loading.is_some();
            match h.data.get(&key).map(|(_, r)| r) {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(tr!("Asking {service}…", service = acct.service_name())).color(pal.secondary));
                    });
                }
                Some(Err(f)) => {
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr!("Could not get your listening history from {service}: {why}.", service = acct.service_name(), why = reason(f)))
                                .color(crate::style::error_color(pal)),
                        )
                        .wrap(),
                    );
                }
                Some(Ok(hist)) => {
                    if loading {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(RichText::new(tr!("Asking {service}…", service = acct.service_name())).color(pal.secondary));
                        });
                    }
                    if let Some(n) = hist.total {
                        ui.label(RichText::new(tr!("{n} plays in all", n = realhires::stats::thousands(n as i64))).color(pal.secondary));
                    }
                    let songs = &h.songs;
                    let in_library = |title: &str, artist: &str| songs.get(&sc::match_key(title, artist)).cloned();
                    egui::ScrollArea::vertical().id_salt("history-lists").max_height((screen.height() - 220.0).max(160.0)).show(ui, |ui| {
                        ui.label(RichText::new(tr!("Played Lately")).font(crate::look::title(15.0)).color(pal.text));
                        if hist.recent.is_empty() {
                            ui.label(RichText::new(tr!("Nothing yet.")).color(pal.secondary));
                        }
                        for l in &hist.recent {
                            ui.horizontal(|ui| {
                                match in_library(&l.title, &l.artist) {
                                    Some(path) => {
                                        let r = crate::icons::button(ui, crate::icons::Icon::Play, 18.0, false, true, tr!("Play"));
                                        hits.push((path.clone(), r.rect));
                                        if r.clicked() {
                                            play = Some(path);
                                        }
                                    }
                                    None => {
                                        ui.add_space(18.0 + ui.spacing().item_spacing.x);
                                    }
                                }
                                let when = if l.now { tr!("Playing now").to_string() } else { l.when.map(when_text).unwrap_or_default() };
                                ui.label(RichText::new(when).color(pal.secondary).monospace());
                                let mut text = format!("{} — {}", l.title, l.artist);
                                if !l.album.is_empty() {
                                    text.push_str(&format!(" · {}", l.album));
                                }
                                ui.add(egui::Label::new(RichText::new(text).color(pal.text)).truncate());
                            });
                        }
                        if acct.kind().has_tops() {
                            ui.add_space(10.0);
                            ui.label(RichText::new(tr!("Top Artists")).font(crate::look::title(15.0)).color(pal.text));
                            if hist.artists.is_empty() {
                                ui.label(RichText::new(tr!("Nothing yet.")).color(pal.secondary));
                            }
                            for (i, x) in hist.artists.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("{:>2}.", i + 1)).color(pal.secondary).monospace());
                                    if artists_here.contains(&realhires::textmatch::fold(&x.name)) {
                                        if ui.link(&x.name).clicked() {
                                            artist = Some(x.name.clone());
                                        }
                                    } else {
                                        ui.label(RichText::new(&x.name).color(pal.text));
                                    }
                                    ui.label(RichText::new(tr!("{n} plays", n = realhires::stats::thousands(x.plays as i64))).color(pal.secondary));
                                });
                            }
                            ui.add_space(10.0);
                            ui.label(RichText::new(tr!("Top Songs")).font(crate::look::title(15.0)).color(pal.text));
                            if hist.songs.is_empty() {
                                ui.label(RichText::new(tr!("Nothing yet.")).color(pal.secondary));
                            }
                            for (i, x) in hist.songs.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("{:>2}.", i + 1)).color(pal.secondary).monospace());
                                    if let Some(path) = in_library(&x.name, &x.artist) {
                                        let r = crate::icons::button(ui, crate::icons::Icon::Play, 18.0, false, true, tr!("Play"));
                                        hits.push((path.clone(), r.rect));
                                        if r.clicked() {
                                            play = Some(path);
                                        }
                                    }
                                    ui.add(egui::Label::new(RichText::new(format!("{} — {}", x.name, x.artist)).color(pal.text)).truncate());
                                    ui.label(RichText::new(tr!("{n} plays", n = realhires::stats::thousands(x.plays as i64))).color(pal.secondary));
                                });
                            }
                        }
                    });
                }
            }
        });
    if let Some(h) = p.scrobble.history.as_mut() {
        h.play_hits = hits;
        if refresh {
            h.data.remove(&(h.account.clone(), h.period));
        }
    }
    if let Some(path) = play {
        p.play_list(vec![path.clone()], Some(&path), "Listening History");
    }
    if let Some(name) = artist {
        p.open_artist(&name);
        p.scrobble.history = None;
        return true;
    }
    let esc = p.confirm.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if !open || esc {
        p.scrobble.history = None;
    }
    true
}
