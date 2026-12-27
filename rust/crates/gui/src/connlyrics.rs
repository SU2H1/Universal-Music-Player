//! 2.55.1 / Android 1.9.1: the lyrics of the songs of another computer's library in use
//! (`connlib.rs`), the user's report of 2026-12-26 "Cant swipe for lyrics though". Its songs come
//! over the network, so the files next to them and their tags cannot be read here: the other
//! computer is asked (`remote::lyrics()`), in a thread of its own, for the song that plays and then
//! for the one after it, whose lyrics are thus there when it begins. A song is asked for again each
//! time it begins, so lyrics that computer saved meanwhile are found; until the answer comes, the
//! lyrics known are shown.

use realhires::lyrics::Status;
use realhires::{connlib, remote};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use crate::player::Player;

/// A song's lyrics as the other computer has them: None when it has none.
type Lyrics = Option<(Status, String)>;

/// How many songs' lyrics are kept.
const KEPT: usize = 50;
/// How long a song whose lyrics could not be asked for waits before it is asked for again.
const RETRY: Duration = Duration::from_secs(10);
/// How many questions run at the same time at most (songs skipped quickly on a slow connection).
const ASKING: usize = 3;

struct Answer {
    path: String,
    result: Result<Lyrics, String>,
}

pub(crate) struct ConnLyrics {
    kept: HashMap<String, Lyrics>,
    /// the song that plays and the one after it, once they were asked for ("" before)
    now: String,
    next: String,
    asking: usize,
    retry_at: Option<Instant>,
    /// the other computer's version sends no lyrics (said in the log once)
    old: bool,
    /// Android 1.17: the address, the pairing and the songs' prefix the add-ons were told of
    told: Option<(String, String, String)>,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
}

impl Default for ConnLyrics {
    fn default() -> ConnLyrics {
        let (tx, rx) = mpsc::channel();
        ConnLyrics { kept: HashMap::new(), now: String::new(), next: String::new(), asking: 0, retry_at: None, old: false, told: None, tx, rx }
    }
}

impl ConnLyrics {
    /// The lyrics of the song at the address `path`, as far as the other computer has said.
    pub(crate) fn of(&self, path: &str) -> Lyrics {
        self.kept.get(path).cloned().flatten()
    }

    /// Tests: whether the other computer has said what lyrics the song has.
    #[cfg(test)]
    pub(crate) fn asked(&self, path: &str) -> bool {
        self.kept.contains_key(path)
    }

    /// Whether nothing was asked for since the library was opened.
    fn unused(&self) -> bool {
        self.now.is_empty() && self.kept.is_empty() && self.asking == 0 && self.told.is_none()
    }

    fn keep(&mut self, path: String, lyrics: Lyrics) {
        if self.kept.len() >= KEPT {
            let (now, next) = (&self.now, &self.next);
            self.kept.retain(|p, _| p == now || p == next);
        }
        self.kept.insert(path, lyrics);
    }
}

impl Player {
    /// Each frame (`connlib_tick()`): the lyrics that came, and the song to ask for.
    pub(crate) fn connected_lyrics_tick(&mut self) {
        let Some(location) = self.connlib.connected.as_ref().map(|c| c.location.clone()) else {
            if !self.connlib.lyrics.unused() {
                self.connlib.lyrics = ConnLyrics::default(); // (an answer under way goes nowhere)
                self.addons.list.bridge.set_far_lyrics(None);
            }
            return;
        };
        self.tell_addons_of_far_lyrics(&location);
        while let Ok(Answer { path, result }) = self.connlib.lyrics.rx.try_recv() {
            let l = &mut self.connlib.lyrics;
            l.asking -= 1;
            match result {
                Ok(lyrics) => {
                    // 2.59.1: so a song marked instrumental is passed over before it begins, though
                    // an older version there does not tell the marks with its library
                    if self.autolists.connected_mark(&path, matches!(lyrics, Some((Status::Instrumental, _)))) {
                        self.ctx.request_repaint(); // (the next song is another one now)
                    }
                    let news = l.of(&path) != lyrics;
                    l.keep(path.clone(), lyrics);
                    if news && self.lyrics.as_ref().is_some_and(|(p, _, _)| *p == path) {
                        self.lyrics = None; // (`lyrics_of_now()` reads them again)
                    }
                }
                Err(e) if e == remote::SENDS_NO_LYRICS => {
                    if !l.old {
                        realhires::applog::warning("Network", &format!("{}: {e}", self.remote_name(&location)));
                    }
                    self.connlib.lyrics.old = true;
                }
                Err(_) => {
                    // (why it does not answer is told by the connection itself)
                    for asked in [&mut l.now, &mut l.next] {
                        if *asked == path {
                            asked.clear();
                        }
                    }
                    l.retry_at = Some(Instant::now() + RETRY);
                }
            }
        }
        if self.connlib.lyrics.old || self.connlib.lyrics.asking >= ASKING {
            return;
        }
        let Some(now) = self.now.as_ref().map(|n| n.path.clone()).filter(|p| self.connlib.owns(p)) else { return };
        if let Some(t) = self.connlib.lyrics.retry_at {
            if Instant::now() < t {
                self.ctx.request_repaint_after(t.saturating_duration_since(Instant::now()));
                return;
            }
            self.connlib.lyrics.retry_at = None;
        }
        if self.connlib.lyrics.now != now {
            self.connlib.lyrics.now = now.clone();
            self.ask_connected_lyrics(&location, now);
        } else if self.connlib.lyrics.asking == 0 {
            let next = self.engine.next_path().filter(|p| self.connlib.owns(p) && *p != self.connlib.lyrics.next);
            if let Some(next) = next {
                self.connlib.lyrics.next = next.clone();
                if !self.connlib.lyrics.kept.contains_key(&next) {
                    self.ask_connected_lyrics(&location, next);
                }
            }
        }
    }

    /// Android 1.17: an add-on that asks for a song's lyrics (`song_data`: Karaoke) gets those of
    /// the other computer's songs too, asked for on the add-on's own thread.
    fn tell_addons_of_far_lyrics(&mut self, location: &str) {
        let token = self.remote_link(location).map(|l| l.token.clone()).unwrap_or_default();
        let prefix = self.connlib.connected.as_ref().map(|c| c.prefix.clone()).unwrap_or_default();
        let whose = (location.to_string(), token, prefix);
        if self.connlib.lyrics.told.as_ref() == Some(&whose) {
            return;
        }
        self.connlib.lyrics.told = Some(whose.clone());
        let (location, token, prefix) = whose;
        let base = remote::Link { location, ..Default::default() }.base();
        self.addons.list.bridge.set_far_lyrics(Some(std::sync::Arc::new(move |path: &str| {
            let code = path.starts_with(&prefix).then(|| connlib::code_of_url(path)).flatten()?;
            Some(remote::lyrics(&base, &token, &code).map(|l| match l {
                Some((Status::Synced, text)) => text,
                _ => String::new(),
            }))
        })));
    }

    /// Asks the computer at `location` for the lyrics of its song at the address `path`.
    fn ask_connected_lyrics(&mut self, location: &str, path: String) {
        let Some(code) = connlib::code_of_url(&path) else { return };
        let Some(token) = self.remote_link(location).map(|l| l.token.clone()) else { return };
        let base = remote::Link { location: location.to_string(), ..Default::default() }.base();
        let (tx, ctx) = (self.connlib.lyrics.tx.clone(), self.ctx.clone());
        let asked = std::thread::Builder::new().name("connected-lyrics".into()).spawn(move || {
            let result = remote::lyrics(&base, &token, &code);
            if tx.send(Answer { path, result }).is_ok() {
                ctx.request_repaint();
            }
        });
        if asked.is_ok() {
            self.connlib.lyrics.asking += 1;
        }
    }
}
