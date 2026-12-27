//! Android 1.14: when the phone connects to the computer's library by itself, in the user's words
//! of 2026-12-27: "Add options to auto connect to desktop".  Settings → Network → "Connect to your
//! computer automatically" (`settings::CONNECT_CHOICES`):
//!
//! * Every time the app opens: after Disconnect as well, to the computer used last (`Link::last`),
//!   or the one paired last.
//! * Unless I disconnected: when the library was in use, or left by itself (`connidle.rs`), as
//!   the app has done since 1.8.  A computer has this one, and no such setting.
//! * Only when I tap Connect: the app opens with the phone's own library, and the line above its
//!   pages has Connect.
//!
//! "Opens" is a start of the app and each return to it from the background.  A library that was
//! chosen and cannot be reached is asked for again as before, whatever is chosen here.

use realhires::settings::CONNECT_CHOICES;

use crate::connidle::Left;
use crate::player::Player;

#[derive(Clone, Copy, PartialEq)]
enum When {
    Always,
    Unless,
    Tapped,
}

impl Player {
    fn connects_when(&self) -> When {
        match CONNECT_CHOICES.iter().position(|c| *c == self.scanner.cfg.connect_when) {
            Some(0) => When::Always,
            Some(2) => When::Tapped,
            _ => When::Unless,
        }
    }

    /// The app has started.
    pub(crate) fn connect_at_start(&mut self) {
        let kept = self.state.connected_library.clone();
        if !kept.is_empty() && self.remote_link(&kept).is_none() {
            self.state.connected_library.clear(); // the pairing was removed
            self.state_dirty = true;
        }
        let kept = !self.state.connected_library.is_empty();
        match self.connects_when() {
            When::Always => self.connect_last(),
            When::Unless if kept => self.connect_last(), // (not asked for just now: it waits for the music)
            When::Tapped if kept => self.connlib.rest.left = Some(Left::Start),
            _ => {}
        }
    }

    /// The app is opened again, and no library is in use, asked for or waiting for the music.
    pub(crate) fn connect_opened_again(&mut self) {
        match self.connects_when() {
            When::Always => self.connect_last(),
            When::Unless if self.connlib.rest.left.is_some() => self.connect_last(),
            _ => {}
        }
    }

    /// Connects to the chosen computer, or else to the one whose library was used last.
    fn connect_last(&mut self) {
        if self.state.connected_library.is_empty() {
            let mut computers = self.state.remote_links.iter().filter(|l| !l.phone);
            let Some(l) = computers.clone().find(|l| l.last).or_else(|| computers.next()) else { return };
            self.state.connected_library = l.location.clone(); // (it is asked for again while it does not answer)
            self.state_dirty = true;
        }
        let location = self.state.connected_library.clone();
        self.connlib.error.clear();
        self.start_connecting(&location);
    }
}
