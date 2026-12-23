//! Android 1.7: the phone's side of copying songs from a computer over a plain USB cable (the
//! user's ask of 2026-12-23, "Make it work via just normal usb connection instead of using network
//! stuff").  The computer's page is `phonesend.rs`; what the two leave for each other in the phone's
//! storage, and why, is `realhires::phoneusb`.
//!
//! Nothing has to be turned on.  On a phone, `tray_tick()` (every frame, also while the app is
//! hidden):
//!
//! * writes the list of what the phone has when the library, the playlists, the marks or the music
//!   folder changed and stayed so for a moment ([`SETTLE`]), in a thread;
//! * takes the notes a computer left, which a thread looks for every [`LOOK`] seconds, adds their
//!   playlists, likes and dislikes and has the library read again.  A note is removed once a list
//!   with its songs is written, so a computer that looks in between still counts them as there.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use realhires::phoneusb::{Gift, Tray};
use realhires::transfer::{Have, Inventory};
use realhires::{n_, netshare, tr, upnp};

use crate::look::Palette;
use crate::player::{count, Player};

/// How often the folder is looked at for a note.
const LOOK: Duration = if cfg!(test) { Duration::from_millis(100) } else { Duration::from_secs(3) };
/// How long nothing changed before the list is written.
const SETTLE: Duration = if cfg!(test) { Duration::from_millis(50) } else { Duration::from_secs(2) };

#[derive(Default)]
pub struct PhoneTray {
    /// the storages' folders (None: not asked yet; empty on a computer)
    pub trays: Option<Vec<Tray>>,
    notes: Option<mpsc::Receiver<(PathBuf, Gift)>>,
    /// notes that were taken, and whether the library was read since
    taken: Vec<PathBuf>,
    read: bool,
    /// the signature last seen and since when, and the one the list was written for
    seen: Option<(u64, Instant)>,
    written: Option<u64>,
    writing: Option<mpsc::Receiver<bool>>,
    /// the computer that brought songs last, and how many
    last: Option<(String, usize)>,
}

fn storages() -> Vec<Tray> {
    #[cfg(target_os = "android")]
    match crate::android::media_dirs() {
        Ok(dirs) => return dirs.iter().filter_map(|d| Tray::of(d)).collect(),
        Err(e) => {
            realhires::applog::warning("Transfer", &format!("The folder a computer reads over USB was not found: {e}"));
        }
    }
    vec![]
}

impl Player {
    fn tray_signature(&mut self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.receive_signature(), self.lib.gen, self.receive_folder(), self.share_name()).hash(&mut h);
        h.finish()
    }

    /// Every frame (see the module's text).
    pub fn tray_tick(&mut self) {
        let trays = self.tray.trays.get_or_insert_with(storages);
        if trays.is_empty() || self.connlib.is_connected() {
            return;
        }
        let trays = trays.clone();
        // ---- what a computer left
        if self.tray.notes.is_none() {
            let (tx, rx) = mpsc::channel();
            let (ctx, trays) = (self.ctx.clone(), trays.clone());
            let _ = std::thread::Builder::new().name("usb-notes".into()).spawn(move || {
                let mut sent: HashSet<PathBuf> = HashSet::new();
                loop {
                    for (path, gift) in trays.iter().flat_map(|t| t.gifts_but(&sent)).collect::<Vec<_>>() {
                        sent.insert(path.clone());
                        if tx.send((path, gift)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                    std::thread::sleep(LOOK);
                }
            });
            self.tray.notes = Some(rx);
        }
        let notes: Vec<(PathBuf, Gift)> = self.tray.notes.as_ref().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for (path, gift) in notes {
            realhires::applog::info(
                "Transfer",
                &format!("{} copied {} songs and {} playlists here over USB", gift.from, gift.songs.len(), gift.playlists.len()),
            );
            let arrivals = gift.arrivals(self.lib.tracks.iter().map(|t| t.path.as_str()));
            if !arrivals.is_empty() {
                self.receive_arrivals(arrivals);
            }
            self.tray.last = Some((gift.from, gift.songs.len()));
            self.tray.taken.push(path);
            self.tray.read = false;
            self.update_library();
        }
        // ---- the list, written while the library is not being read
        if let Some(done) = self.tray.writing.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.tray.writing = None;
            // (`written` is empty when the list was begun before the note's songs were read)
            if done && self.tray.read && self.tray.written.is_some() {
                for p in self.tray.taken.drain(..) {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
        if self.reading_library() {
            self.tray.seen = None;
            return;
        }
        if !self.tray.taken.is_empty() && !self.tray.read {
            // (the library was read since the note came: `update_library()` began at once)
            self.tray.read = true;
            self.tray.written = None;
        }
        let sig = self.tray_signature();
        if self.tray.written == Some(sig) || self.tray.writing.is_some() {
            return;
        }
        let since = match self.tray.seen {
            Some((s, t)) if s == sig => t,
            _ => {
                self.tray.seen = Some((sig, Instant::now()));
                Instant::now()
            }
        };
        if since.elapsed() < SETTLE {
            self.ctx.request_repaint_after(SETTLE);
            return;
        }
        self.tray.written = Some(sig);
        let codes = |v: &[String]| v.iter().filter(|p| !upnp::is_network_path(p)).map(|p| netshare::song_hash(p)).collect::<Vec<_>>();
        let mut inv = Inventory {
            name: self.share_name(),
            playlists: self.state.playlists.iter().map(|p| (p.name.clone(), codes(&p.songs))).collect(),
            liked: codes(&self.state.liked),
            disliked: codes(&self.state.disliked),
            ..Default::default()
        };
        let folder = self.receive_folder().map(|f| realhires::paths::abspath(&f)).unwrap_or_default();
        let (tracks, extensions) = (self.lib.tracks.clone(), self.scanner.cfg.extension_set());
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        let _ = std::thread::Builder::new().name("usb-list".into()).spawn(move || {
            realhires::background_thread();
            inv.songs = tracks.iter().filter(|t| !upnp::is_network_path(&t.path)).map(|t| Have { path: t.path.clone(), ..Have::of(t) }).collect();
            // (the storage the music folder is on; without one the first says that there is none)
            let shelf = trays.iter().enumerate().find_map(|(i, t)| Some((i, t.shelf(inv.clone(), &folder, extensions.clone())?)));
            let (at, shelf) = shelf.unwrap_or_else(|| (0, realhires::phoneusb::Shelf { inv, ..Default::default() }));
            let wrote = trays[at].write(&shelf);
            for (_, t) in trays.iter().enumerate().filter(|(i, _)| *i != at) {
                t.clear();
            }
            if let Err(e) = &wrote {
                realhires::applog::warning("Transfer", &format!("The list a computer reads over USB could not be written: {e}"));
            }
            let _ = tx.send(wrote.is_ok());
            ctx.request_repaint();
        });
        self.tray.writing = Some(rx);
    }

    /// The top of a phone's Network page: how a USB cable is used, and what it brought last.
    pub fn tray_part(&mut self, ui: &mut Ui, pal: &Palette) {
        let secondary = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).color(pal.secondary));
        secondary(
            ui,
            tr!("Connect this phone to the computer with a USB cable, tap the USB notification and choose File transfer. Then open Universal Music Player on the computer: this phone is on its Network page."),
        );
        ui.add_space(4.0);
        secondary(
            ui,
            tr!("The desktop app sees which of its songs are not on this phone and copies those, with their lyrics files, your playlists, likes and dislikes. Nothing on this phone is deleted."),
        );
        if let Some((from, n)) = &self.tray.last {
            ui.add_space(4.0);
            let songs = count(*n, n_!("1 song was saved"), n_!("{n} songs were saved"));
            ui.label(RichText::new(tr!("From {name}: {songs}.", name = from, songs = songs)).color(pal.text));
        }
        ui.add_space(12.0);
    }
}
