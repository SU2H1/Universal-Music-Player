//! 2.43 / Android 1.6: the phone's side of copying songs from a computer (the user's ask of
//! 2026-12-22, "seamless file transfer via app to apk"); the computer's page is `phonesend.rs`,
//! the shared part and its rules are `realhires::transfer`.
//!
//! * The switch is "Receive songs over Wi-Fi" (`receive_songs`, a phone's setting only), at
//!   the top of the phone's Network page and in Settings → Network.  While it is on, the paired
//!   remote's server runs (`remotectl.rs`) and its inbox is open (`receive_open()`).
//! * `receive_tick()` (every frame, also while the app is hidden) adds the playlists, likes and
//!   dislikes that arrived, reads the library again when songs did, and tells Android to keep the
//!   app running while a computer is connected (`Receiving.java`).
//! * The Network page's part (`receive_part()`) says how a computer finds the phone, shows the
//!   pairing code, and how far the copying is.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use realhires::transfer::{self, Arrival, Receive};
use realhires::{netshare, tr};

use crate::look::{self, Palette};
use crate::player::{Page, Player};

/// The library is read again when no song arrived for this long…
const QUIET: Duration = Duration::from_secs(3);
/// …and, in a long transfer, this often.
const EVERY: Duration = Duration::from_secs(120);
/// How long the app is kept running after a computer asked or sent something: the user may still
/// be choosing songs on it.
const CHOOSING: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct Receiving {
    /// what the inbox was given last (the library folder, playlists, likes and dislikes)
    given: Option<u64>,
    /// songs arrived that the library has not been asked to read yet
    unread: bool,
    asked: Option<Instant>,
    /// what Android was told last (receiving, the notification's title and text)
    told: Option<(bool, String, String)>,
    /// this phone's addresses, asked again every few seconds while the page shows
    addresses: Option<(Instant, Vec<String>)>,
}

impl Receiving {
    /// The server stopped: the inbox is filled again when it runs the next time.
    pub fn closed(&mut self) {
        self.given = None;
    }
}

impl Player {
    /// Turns receiving on or off.
    pub fn set_receive(&mut self, on: bool) {
        self.scanner.cfg.receive_songs = on;
        self.scanner.save_settings();
        self.remote_check_now();
    }

    /// Where received songs are saved: the first library folder.
    pub fn receive_folder(&self) -> Option<String> {
        self.scanner.cfg.library_folders.iter().find(|f| !f.trim().is_empty()).cloned()
    }

    pub(crate) fn receive_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.scanner.cfg.library_folders.hash(&mut h);
        self.scanner.cfg.extension_set().hash(&mut h);
        for p in &self.state.playlists {
            (&p.name, &p.songs).hash(&mut h);
        }
        (&self.state.liked, &self.state.disliked).hash(&mut h);
        h.finish()
    }

    /// Every two seconds while the server runs: opens the inbox, tells it what changed here, or
    /// closes it.  It opens once the library is known (a computer would else be told that the
    /// phone is empty), and not while another computer's library is in use here.
    pub fn receive_open(&mut self, hub: &Arc<realhires::remote::Hub>) {
        let inbox = hub.inbox();
        if !self.scanner.cfg.receive_songs || self.connlib.is_connected() {
            if inbox.is_open() {
                inbox.set(None);
            }
            self.receiving.given = None;
            return;
        }
        if !inbox.is_open() && (self.remote.songs_gen.is_none() || self.lib_progress.is_some()) {
            return;
        }
        let sig = self.receive_signature();
        if inbox.is_open() && self.receiving.given == Some(sig) {
            return;
        }
        self.receiving.given = Some(sig);
        inbox.set(Some(Receive {
            folder: self.receive_folder().map(std::path::PathBuf::from).unwrap_or_default(),
            extensions: self.scanner.cfg.extension_set(),
            playlists: self.state.playlists.iter().map(|p| (p.name.clone(), p.songs.clone())).collect(),
            liked: self.state.liked.clone(),
            disliked: self.state.disliked.clone(),
        }));
    }

    /// Every frame: what arrived.
    pub fn receive_tick(&mut self) {
        self.download_tick(); // Android 1.10: songs this phone takes from a computer's library
        let hub = self.remote.hub.clone();
        let idle = hub.as_ref().and_then(|h| self.receive_arrived(h));
        self.receive_background(hub.as_ref(), idle);
    }

    /// What a computer sent; how long ago one last asked for anything.
    fn receive_arrived(&mut self, hub: &Arc<realhires::remote::Hub>) -> Option<Duration> {
        let inbox = hub.inbox();
        let arrivals = inbox.take_arrivals();
        if !arrivals.is_empty() {
            self.receive_arrivals(arrivals);
            self.remote_check_now(); // (the inbox is told how it is here now)
        }
        self.receiving.unread |= inbox.take_fresh() > 0;
        let idle = inbox.idle();
        if self.receiving.unread {
            let quiet = idle.is_none_or(|i| i >= QUIET);
            let first = *self.receiving.asked.get_or_insert_with(Instant::now);
            if (quiet || first.elapsed() >= EVERY) && self.lib_progress.is_none() {
                self.receiving.unread = false;
                self.receiving.asked = None;
                self.update_library();
            } else {
                self.ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        idle
    }

    pub(crate) fn receive_arrivals(&mut self, arrivals: Vec<Arrival>) {
        let now = crate::player::wall_clock();
        for a in arrivals {
            match a {
                Arrival::Playlist(name, songs) => {
                    let id = self.state.playlists.iter().find(|p| transfer::same_name(&p.name, &name)).map(|p| p.id.clone());
                    match id.and_then(|id| self.state.playlists.iter_mut().find(|p| p.id == id)) {
                        Some(p) => p.songs = transfer::merged_playlist(&p.songs, &songs),
                        None => {
                            self.state.create_playlist(&name, &songs, now);
                        }
                    }
                }
                Arrival::Marks(liked, disliked) => {
                    let (l, d) = transfer::new_marks(&liked, &disliked, &self.state.liked, &self.state.disliked);
                    self.state.liked.extend(l);
                    self.state.disliked.extend(d);
                    for list in [&mut self.state.liked, &mut self.state.disliked] {
                        list.sort();
                        list.dedup();
                    }
                    self.likes_gen += 1;
                    if let Some(q) = self.queue.as_mut() {
                        q.disliked = self.state.disliked.iter().cloned().collect();
                    }
                }
            }
        }
        self.save_state();
        if self.now.is_some() {
            self.update_next();
        }
    }

    /// Android stops an app that is not in front after a while: while a computer is connected, or
    /// songs are downloaded from one (Android 1.10), a notification keeps this one running.
    fn receive_background(&mut self, hub: Option<&Arc<realhires::remote::Hub>>, idle: Option<Duration>) {
        let on = self.remote.server.is_some() && hub.is_some_and(|h| h.inbox().is_open());
        let p = hub.map(|h| h.inbox().progress()).unwrap_or_default();
        let (title, text) = if let Some(told) = self.download_told() {
            told
        } else if on && idle.is_some_and(|i| i < CHOOSING) {
            let copying = p.running(idle);
            let title = tr!("Songs from a computer").to_string();
            let text = if copying {
                tr!("Receiving song {i} of {n} from {name}", i = p.song, n = p.of, name = p.from).to_string()
            } else if p.song > 0 {
                crate::player::count(p.saved, realhires::n_!("1 song was saved"), realhires::n_!("{n} songs were saved"))
            } else {
                tr!("{name} is connected.", name = p.from).to_string()
            };
            (title, text)
        } else {
            (String::new(), String::new())
        };
        let now = (on, title, text);
        if self.receiving.told.as_ref() == Some(&now) || (self.receiving.told.is_none() && !on && now.1.is_empty()) {
            return;
        }
        #[cfg(target_os = "android")]
        crate::android::receiving(now.0, &now.1, &now.2);
        self.receiving.told = Some(now);
    }

    /// What Android was told last: whether the phone receives, and the notification (tests).
    #[cfg(test)]
    pub fn receive_told(&self) -> Option<(bool, String, String)> {
        self.receiving.told.clone()
    }

    fn receive_addresses(&mut self) -> Vec<String> {
        let old = self.receiving.addresses.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(3));
        if old {
            let port = self.remote.server.as_ref().map(|s| s.port).unwrap_or(realhires::remote::DEFAULT_PORT);
            let shown = |ip: &std::net::Ipv4Addr| if port == realhires::remote::DEFAULT_PORT { ip.to_string() } else { format!("{ip}:{port}") };
            let list = netshare::local_addresses().iter().map(shown).collect();
            self.receiving.addresses = Some((Instant::now(), list));
        }
        self.receiving.addresses.as_ref().map(|(_, l)| l.clone()).unwrap_or_default()
    }

    /// The top of a phone's Network page: receiving songs from a computer.
    pub fn receive_part(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.label(RichText::new(tr!("Songs from a computer")).font(look::title(17.0)).color(pal.text));
        ui.add_space(4.0);
        self.tray_part(ui, pal); // Android 1.7: over a plain USB cable, with nothing to turn on
        let mut on = self.scanner.cfg.receive_songs;
        if ui.checkbox(&mut on, tr!("Receive songs over Wi-Fi")).changed() {
            self.set_receive(on);
        }
        ui.add_space(4.0);
        let secondary = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).color(pal.secondary));
        if !on {
            secondary(
                ui,
                tr!("For copying without a cable, on the same Wi-Fi network or this phone's own hotspot."),
            );
            ui.add_space(16.0);
            return;
        }
        if self.connlib.is_connected() {
            secondary(ui, tr!("Another computer's library is in use here. Disconnect it first to receive songs."));
            ui.add_space(16.0);
            return;
        }
        if !self.remote.error.is_empty() {
            ui.label(RichText::new(realhires::i18n::tr_text(&self.remote.error)).color(pal.accent));
            ui.add_space(16.0);
            return;
        }
        let ready = self.remote.server.is_some() && self.remote.hub.as_ref().is_some_and(|h| h.inbox().is_open());
        if !ready {
            secondary(ui, tr!("Getting ready to receive songs…"));
            ui.ctx().request_repaint_after(Duration::from_millis(500));
            ui.add_space(16.0);
            return;
        }
        let hub = self.remote.hub.clone().unwrap();
        // ---- a computer is copying
        let p = hub.inbox().progress();
        let busy = p.running(hub.inbox().idle());
        if p.song > 0 {
            if busy {
                ui.label(RichText::new(tr!("Receiving song {i} of {n} from {name}", i = p.song, n = p.of, name = p.from)).color(pal.text));
                ui.add(egui::ProgressBar::new(p.song.saturating_sub(1) as f32 / p.of.max(1) as f32).desired_height(6.0));
                ui.add(egui::Label::new(RichText::new(&p.file).color(pal.secondary).small()).truncate());
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            } else {
                let saved = crate::player::count(p.saved, realhires::n_!("1 song was saved"), realhires::n_!("{n} songs were saved"));
                ui.label(RichText::new(tr!("From {name}: {songs}.", name = p.from, songs = saved)).color(pal.text));
            }
            if !p.error.is_empty() {
                ui.label(RichText::new(realhires::i18n::tr_text(&p.error)).color(pal.accent));
            }
            ui.add_space(8.0);
        }
        // ---- how the computer finds this phone
        secondary(ui, &tr!("On the computer, open Network in Universal Music Player. This phone is listed there under Phones as “{name}”.", name = hub.name()));
        ui.add_space(6.0);
        secondary(
            ui,
            tr!("Both must be on the same Wi-Fi network, or the computer on this phone's own hotspot."),
        );
        let addresses = self.receive_addresses();
        if !addresses.is_empty() {
            ui.add_space(6.0);
            secondary(ui, tr!("If it is not listed, type this address on the computer's Network page:"));
            for a in &addresses {
                ui.label(RichText::new(a).font(look::title(16.0)).color(pal.accent));
            }
        }
        if let Some(f) = self.receive_folder() {
            ui.add_space(6.0);
            secondary(ui, &tr!("Songs are saved in {folder}.", folder = f));
        } else {
            ui.add_space(6.0);
            ui.label(RichText::new(tr!("Songs need a music folder to go to. Add one in Settings → Library.")).color(pal.accent));
            if ui.button(tr!("Settings")).clicked() {
                self.settings_group = crate::pages::settings_tab_of("Library");
                self.go(Page::Settings);
                return;
            }
        }
        self.pairing_part(ui, pal);
        ui.add_space(20.0);
    }
}
