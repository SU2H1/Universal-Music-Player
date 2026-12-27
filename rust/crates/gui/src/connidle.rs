//! Android 1.13: the phone leaves the computer's library by itself, in the user's words of
//! 2026-12-26: "After 5 minutes of not playing a song disconnect automatically".
//!
//! * `rest_tick()`: once no song has played for as long as was chosen (5 minutes at first), the library is left as with Disconnect
//!   (`rest_library()`): the phone's own is back, the connection ends, and the paused song's
//!   notification goes.  Not while somebody uses the app (a touch in the last minute), while
//!   songs are downloaded from there or a change made here could not be sent yet, or while the
//!   computer itself is played on (Play On).
//! * The choice of the library stays (`PlayerState::connected_library`), so the app connects by
//!   itself when it is opened again, or at its next start (`connauto.rs`).  While it stays open
//!   the line above the pages has Connect.
//! * The paused song is there again then, where it was (`back_to_paused()`): with its Up Next
//!   while the app has kept running, else with its album (`remote::Link::paused` in player.json).
//! * Settings → Network → "Disconnect when no song plays" has the time, or Never (`disconnect_after`;
//!   the user's asks of 2026-12-27, "Add option to disable auto disconnect" and "disconnect after X
//!   minute or never").
//! * Only on Android: a computer's window stays open all day.

use std::time::{Duration, Instant, SystemTime};

use realhires::connlib::code_of_url;
use realhires::playqueue::PlayQueue;
use realhires::tr;

use crate::player::{Page, Player};

/// Somebody who touched the app so short a time ago uses it.
const IN_USE: Duration = Duration::from_secs(60);

/// Why a computer's library that was chosen is not in use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Left {
    /// no song had played for so many minutes
    Idle(u64),
    /// 1.14: the app has started, and connects only with a tap (`connauto.rs`)
    Start,
}

impl Left {
    /// The sentence for it.
    pub fn text(self) -> String {
        match self {
            Left::Idle(1) => tr!("No song played for 1 minute.").to_string(),
            Left::Idle(60) => tr!("No song played for 1 hour.").to_string(),
            Left::Idle(n) => tr!("No song played for {n} minutes.", n = n).to_string(),
            Left::Start => tr!("Not connected").to_string(),
        }
    }
}

/// What the paused song goes on with: Up Next, its name and its page.
struct UpNext {
    location: String,
    queue: PlayQueue,
    name: String,
    page: Option<Page>,
    /// the full-screen player was open
    full: bool,
}

pub(crate) struct Rest {
    /// the library is left by itself: on a phone
    pub on: bool,
    /// (the tests': a second or so in place of the minutes)
    pub soon: Option<Duration>,
    /// since when no song plays: a phone that sleeps stops the first clock, not the second
    quiet: Option<(Instant, SystemTime)>,
    /// the last touch
    touched: Option<Instant>,
    /// the library is not in use although it was chosen: it was left by itself, or waits for a tap
    pub left: Option<Left>,
    up_next: Option<UpNext>,
    /// Play was pressed outside the app (the widget): the song plays once it is back
    play: bool,
}

impl Default for Rest {
    fn default() -> Rest {
        Rest { on: cfg!(target_os = "android"), soon: None, quiet: None, touched: None, left: None, up_next: None, play: false }
    }
}

impl Rest {
    /// The library is used again, or the user left it.
    pub fn over(&mut self) {
        self.left = None;
        self.quiet = None;
    }

    /// Nothing waits to be played again (the user disconnected, or the computer did not answer).
    pub fn give_up(&mut self) {
        self.play = false;
    }
}

impl Player {
    /// Each tick while another computer's library is in use.
    pub(crate) fn rest_tick(&mut self, shown_again: bool) {
        let Some(minutes) = self.scanner.cfg.disconnect_minutes().filter(|_| self.connlib.rest.on) else {
            self.connlib.rest.quiet = None; // (chosen later, the minutes start then)
            return;
        };
        let after = self.connlib.rest.soon.unwrap_or(Duration::from_secs(minutes * 60));
        let Some(c) = &self.connlib.connected else {
            self.connlib.rest.quiet = None;
            return;
        };
        // (2.60: a remote in use needs the connection all the same, however long nobody touches it)
        let remote = self.on_addon_remote() && !self.connlib.hidden;
        let busy = self.is_playing() || self.engine.on_computer() || self.downloads_from(&c.key) || c.has_unsent() || remote;
        if busy || shown_again {
            self.connlib.rest.quiet = None;
        }
        // (while the app is hidden its input is that of the last frame)
        let touched = !self.connlib.hidden
            && self.ctx.input(|i| {
                let typed = |e: &egui::Event| matches!(e, egui::Event::Text(_) | egui::Event::Key { .. } | egui::Event::Ime(_) | egui::Event::MouseWheel { .. });
                i.pointer.any_down() || i.pointer.any_released() || i.any_touches() || i.events.iter().any(typed)
            });
        let rest = &mut self.connlib.rest;
        if touched {
            rest.touched = Some(Instant::now());
        }
        let (since, clock) = *rest.quiet.get_or_insert_with(|| (Instant::now(), SystemTime::now()));
        let idle = since.elapsed().max(clock.elapsed().unwrap_or_default());
        let used = rest.touched.is_some_and(|t| t.elapsed() < after.min(IN_USE));
        if idle >= after && !used {
            self.rest_library(minutes);
        }
    }

    /// Leaves the computer's library by itself; what was paused is kept.
    fn rest_library(&mut self, minutes: u64) {
        let Some(c) = &self.connlib.connected else { return };
        let (location, name) = (c.location.clone(), c.name.clone());
        let now = self.now.as_ref().filter(|n| n.active && self.connlib.owns(&n.path)).map(|n| n.path.clone());
        let paused = now.and_then(|p| code_of_url(&p)).map(|code| (code, self.engine.position().unwrap_or(0.0)));
        let up_next = self.queue.take().filter(|_| paused.is_some()).map(|queue| UpNext {
            location: location.clone(),
            queue,
            name: self.queue_name.clone(),
            page: self.queue_page.clone(),
            full: self.full_screen.is_some(),
        });
        self.leave_full_screen();
        self.leave_connected(true);
        realhires::applog::info("Network", &format!("The library of {name} was left by itself: no song had played for {minutes} min."));
        self.connlib.rest.left = Some(Left::Idle(minutes));
        self.connlib.rest.up_next = up_next;
        self.state.connected_library = location.clone();
        if let Some(l) = self.state.remote_links.iter_mut().find(|l| l.location == location) {
            l.paused = paused;
        }
        self.save_state();
    }

    /// The song that was paused when the library was left by itself is there again, where it was.
    pub(crate) fn back_to_paused(&mut self) {
        let play = std::mem::take(&mut self.connlib.rest.play);
        let up_next = self.connlib.rest.up_next.take();
        let Some(location) = self.connlib.connected.as_ref().map(|c| c.location.clone()) else { return };
        let link = self.state.remote_links.iter_mut().find(|l| l.location == location);
        let Some((code, at)) = link.and_then(|l| l.paused.take()) else { return };
        self.state_dirty = true;
        let song = self.lib.tracks.iter().find(|t| code_of_url(&t.path).is_some_and(|c| c == code));
        let Some(path) = song.map(|t| t.path.clone()) else { return };
        match up_next.filter(|u| u.location == location && u.queue.current() == Some(path.as_str())) {
            Some(mut u) => {
                u.queue.set_library(self.lib.songs.clone());
                self.queue = Some(u.queue);
                self.queue_gen += 1;
                self.queue_name = u.name;
                self.queue_page = u.page;
                if u.full && self.full_screen.is_none() {
                    self.toggle_full_screen(); // (it closes again when another page is opened now)
                }
            }
            None => self.queue_its_album(&path),
        }
        self.play_path_at(&path, at, !play);
    }

    /// The user disconnected: the paused song of that library is not kept.
    pub(crate) fn forget_paused(&mut self) {
        self.connlib.rest.up_next = None;
        let location = &self.state.connected_library;
        if let Some(l) = self.state.remote_links.iter_mut().find(|l| l.location == *location) {
            l.paused = None;
        }
    }

    /// Play, pressed outside the app after the library was left with a paused song: that song goes
    /// on once the library is back.  False: there is none.
    pub(crate) fn play_paused_there(&mut self) -> bool {
        let location = self.state.connected_library.clone();
        if self.connlib.rest.left.is_none() || self.remote_link(&location).is_none_or(|l| l.paused.is_none()) {
            return false;
        }
        self.connect_library(&location);
        self.connlib.rest.play = true;
        true
    }
}
