//! The song playing now on the user's Discord profile (the user's ask of 2026-12-22, "Discord
//! status: shows what you're playing on your profile"); `realhires::discord` talks to the
//! Discord app on this computer.
//!
//! `discord_tick()` (every frame, and while the window is hidden) tells it what plays while
//! Settings → Scrobbling → "Show what I'm playing on Discord" is on (off until the user turns
//! it on, and each profile's own): the song's tags and where it is, nothing while it is paused
//! or stopped.  The album's cover is looked up in a thread, one album at a time
//! (`discord::cover_address()`): the song shows at once with the app's icon, and with its
//! cover once that is found.  A lookup that failed is made again after `RETRY_AFTER`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::RichText;
use realhires::coverart::CoverArtClient;
use realhires::discord::{self, Playing, Presence, State, Timing};
use realhires::i18n::tr_text;
use realhires::musicbrainz::MusicBrainzClient;
use realhires::tr;
use realhires::webinfo::{InfoStore, Sources, WebError};

use crate::look::Palette;
use crate::player::Player;

/// A cover whose lookup failed (no network, a busy service) is looked up again after this long.
const RETRY_AFTER: Duration = Duration::from_secs(600);

enum Cover {
    /// its address ("": the archive has none)
    Known(String),
    Failed(Instant),
}

#[derive(Default)]
pub struct DiscordStatus {
    /// the connection while the setting is on
    presence: Option<Presence>,
    /// `discord::cover_key()` -> what is known of the album's cover
    covers: HashMap<String, Cover>,
    /// the album looked up now, and its answer (None: the lookup failed)
    looking: Option<(String, Receiver<Option<String>>)>,
    stop: Arc<AtomicBool>,
    /// how the thread waits (tests)
    pub timing: Timing,
}

impl Drop for DiscordStatus {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl DiscordStatus {
    /// How it stands (None while the setting is off).
    pub fn state(&self) -> Option<State> {
        self.presence.as_ref().map(Presence::state)
    }

    fn poll(&mut self) {
        let Some((key, rx)) = &self.looking else { return };
        let cover = match rx.try_recv() {
            Ok(Some(url)) => Cover::Known(url),
            Ok(None) | Err(TryRecvError::Disconnected) => Cover::Failed(Instant::now()),
            Err(TryRecvError::Empty) => return,
        };
        self.covers.insert(key.clone(), cover);
        self.looking = None;
    }

    /// The address of the album's cover, once known; looked up when it is not.
    fn cover(&mut self, ctx: &egui::Context, artist: &str, album: &str, musicbrainz: &str) -> String {
        if album.is_empty() || artist.is_empty() {
            return String::new();
        }
        let key = discord::cover_key(artist, album);
        match self.covers.get(&key) {
            Some(Cover::Known(url)) => return url.clone(),
            Some(Cover::Failed(at)) if at.elapsed() < RETRY_AFTER => return String::new(),
            _ if self.looking.is_some() => return String::new(),
            _ => {}
        }
        let (tx, rx) = mpsc::channel();
        let (ctx, stop) = (ctx.clone(), self.stop.clone());
        let (artist, album, server) = (artist.to_string(), album.to_string(), Sources::new(musicbrainz).musicbrainz);
        std::thread::spawn(move || {
            let store = InfoStore::open(None).ok();
            let mut mb = MusicBrainzClient::new(&server).with_stop(stop.clone());
            let mut art = CoverArtClient::new(None).with_stop(stop);
            let found = discord::cover_address(store.as_ref(), &mut mb, &mut art, &album, &artist);
            if let Err(WebError::Failed(why)) = &found {
                realhires::applog::warning("discord", &format!("The cover shown on Discord could not be looked up: {why}"));
            }
            let _ = tx.send(found.ok().map(Option::unwrap_or_default));
            ctx.request_repaint();
        });
        self.looking = Some((key, rx));
        String::new()
    }
}

impl Player {
    /// What the profile shows now.
    fn discord_playing(&mut self) -> Option<Playing> {
        if !self.is_playing() {
            return None;
        }
        let track = self.lib.track(&self.now.as_ref()?.path)?;
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
        let mut playing = Playing::of(track, self.engine.position().unwrap_or(0.0), now_ms)?;
        playing.cover = self.discord.cover(&self.ctx, discord::album_artist(track), track.album.trim(), &self.scanner.cfg.musicbrainz_server);
        Some(playing)
    }

    /// Each frame (and while the window is hidden): tells Discord what plays.
    pub(crate) fn discord_tick(&mut self) {
        if cfg!(target_os = "android") {
            return;
        }
        if !self.scanner.cfg.discord_status {
            self.discord.presence = None; // (takes away what was shown)
            return;
        }
        if self.discord.presence.is_none() {
            let ctx = self.ctx.clone();
            self.discord.presence = Some(Presence::start(discord::app_id(), self.discord.timing, move || ctx.request_repaint()));
        }
        self.discord.poll();
        let playing = self.discord_playing();
        if let Some(p) = &self.discord.presence {
            p.set(playing);
        }
    }

    /// Settings → Scrobbling, under the settings: whether Discord shows it, and why not.
    pub(crate) fn discord_settings(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let Some(state) = self.discord.state() else { return };
        let (text, bad) = match state {
            State::Looking => (tr!("Looking for the Discord app…").to_string(), false),
            State::NotRunning => (tr!("The Discord app is not running on this computer. Once it is, your songs show there by themselves.").to_string(), true),
            State::Connected(user) => (tr!("Connected to Discord as {user}.", user = user), false),
            State::Refused(why) => (tr!("Discord refused the connection: {why}.", why = tr_text(&why)), true),
        };
        ui.add_space(6.0);
        let color = if bad { crate::style::error_color(pal) } else { pal.secondary };
        ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
    }
}
