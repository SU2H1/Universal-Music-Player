//! Android 1.10: songs of the computer's library in use, copied to the phone (the user's ask of
//! 2026-12-26: "When user is connected to their PC via APK, user should be allowed to download
//! songs locally on their phone"); what loads them, and its rules, is `realhires::download`.
//!
//! * Download to This Phone stands in the menus of songs, of chosen songs, and of an album, an
//!   artist (and the other groups) and a playlist (`download_row()`), while a computer's library
//!   is in use.
//! * The line above the pages (`download_panel()`) says how far it is, with Stop; why it ended
//!   early, with Try Again; and what was saved.  It goes away by itself when nothing went wrong.
//! * `download_tick()` (every frame, also while the app is hidden): the phone's own library is
//!   read again once it is shown and songs came.  Disconnect does not end the downloads: the
//!   connection inside the app ends when they do.  Android keeps the app running meanwhile
//!   (`receive_background()`, `Receiving.java`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, CornerRadius, FontId, Frame, Margin, Rect, RichText, Sense, Ui};
use realhires::download::{self, Downloads, Place, Progress, Stand, Wanted};
use realhires::i18n::tr_text;
use realhires::musiclib::Library;
use realhires::{fix, n_, netshare, remote, tr};

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::pages::elided;
use crate::phonealbum::menu_row;
use crate::player::{count, Player};

/// While songs still come, the phone's own library is read again this often.
const EVERY: Duration = Duration::from_secs(120);
/// How long the line says that all is saved.
const SEEN: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct Downloading {
    all: Option<Arc<Downloads>>,
    /// the computer the songs come from, and its key ("" without one, `linkctl.rs`)
    name: String,
    key: String,
    /// songs came that the phone's own library does not list yet
    unread: bool,
    asked: Option<Instant>,
    /// it ran in the last frame
    ran: bool,
    /// since when the line has said how it ended
    ended: Option<Instant>,
}

impl Downloading {
    pub fn progress(&self) -> Progress {
        self.all.as_ref().map(|d| d.progress()).unwrap_or_default()
    }

    pub fn running(&self) -> bool {
        self.all.as_ref().is_some_and(|d| d.running())
    }
}

impl Player {
    /// The menus' Download to This Phone for `songs` (true: it was chosen).  Only for a
    /// computer's library in use.  A song alone says that it is on its way or here.
    pub(crate) fn download_row(&mut self, ui: &mut Ui, pal: &Palette, id: &'static str, songs: &[String]) -> bool {
        if !songs.iter().any(|p| self.connlib.owns(p)) {
            return false;
        }
        let stand = match songs {
            [one] => self.downloading.all.as_ref().and_then(|d| d.stand(one)),
            _ => None,
        };
        let (icon, label) = match stand {
            Some(Stand::Coming) => (Icon::Phone, tr!("Downloading…")),
            Some(Stand::Here) => (Icon::Check, tr!("On This Phone")),
            None => (Icon::Phone, tr!("Download to This Phone")),
        };
        let chosen = menu_row(ui, pal, icon, label, stand != Some(Stand::Coming), id);
        if chosen {
            self.download_songs(songs);
        }
        chosen
    }

    /// Loads these songs of the library in use, after those that are being loaded.
    pub(crate) fn download_songs(&mut self, paths: &[String]) {
        let Some((location, name)) = self.connlib.connected.as_ref().map(|c| (c.location.clone(), c.name.clone())) else { return };
        let Some((key, token)) = self.remote_link(&location).map(|l| (l.key.clone(), l.token.clone())) else { return };
        let base = remote::Link { location, ..Default::default() }.base();
        let songs: Vec<Wanted> = paths
            .iter()
            .filter(|p| self.connlib.owns(p))
            .filter_map(|p| self.lib.track(p))
            .map(|t| Wanted { track: t.clone(), base: base.clone(), token: token.clone() })
            .collect();
        if songs.is_empty() {
            return;
        }
        realhires::applog::info("Transfer", &format!("Loading songs of {name} onto this phone: {}.", songs.len()));
        (self.downloading.name, self.downloading.key) = (name, key);
        self.downloading.ended = None;
        let place = self.download_place();
        let ctx = self.ctx.clone();
        let all = self.downloading.all.get_or_insert_with(|| {
            Downloads::new(Box::new(|| Library::open(None).map(|l| l.tracks()).unwrap_or_default()), Box::new(move || ctx.request_repaint()))
        });
        all.add(songs, place);
    }

    fn download_place(&self) -> Place {
        Place { folder: self.receive_folder().map(std::path::PathBuf::from).unwrap_or_default(), extensions: self.scanner.cfg.extension_set() }
    }

    fn download_again(&mut self) {
        let place = self.download_place();
        self.link.done_with(&self.downloading.key, false);
        self.downloading.ended = None;
        if let Some(d) = &self.downloading.all {
            d.again(place);
        }
    }

    /// Whether songs still come from the computer with this key.
    pub(crate) fn downloads_from(&self, key: &str) -> bool {
        self.downloading.running() && self.downloading.key == key
    }

    /// Every frame: what came, and the end.
    pub(crate) fn download_tick(&mut self) {
        let Some(d) = self.downloading.all.clone() else { return };
        let running = d.running();
        if !running && !self.connlib.is_connected() {
            d.left();
        }
        self.downloading.unread |= d.take_fresh() > 0;
        // (while the computer's library is shown, Disconnect reads the phone's own again)
        if self.downloading.unread && !self.connlib.is_connected() && self.lib_progress.is_none() {
            let long_ago = self.downloading.asked.is_none_or(|t| t.elapsed() >= EVERY);
            if !running || long_ago {
                self.downloading.unread = false;
                self.downloading.asked = Some(Instant::now());
                self.update_library();
            }
        }
        if std::mem::replace(&mut self.downloading.ran, running) && !running {
            // the connection was kept for the songs only
            let used = self.connlib.connected.as_ref().is_some_and(|c| c.key == self.downloading.key) || self.engine.on_computer();
            if !used {
                self.link.done_with(&self.downloading.key, true);
            }
        }
    }

    /// What Android's notification says while songs come: its title and its text.
    pub(crate) fn download_told(&self) -> Option<(String, String)> {
        let p = self.downloading.progress();
        p.running.then(|| {
            let song = tr!("Song {i} of {n}", i = (p.done + 1).min(p.of), n = p.of).to_string();
            (tr!("Downloading songs").to_string(), if p.title.is_empty() { song } else { format!("{song}: {}", p.title) })
        })
    }

    /// The line above a phone's pages while songs are loaded, and how it ended.
    pub(crate) fn download_panel(&mut self, ui: &mut Ui, pal: &Palette) {
        let p = self.downloading.progress();
        if p.of == 0 && p.error.is_empty() {
            return;
        }
        let clean = p.error.is_empty() && p.failed.is_empty();
        if !p.running {
            let since = *self.downloading.ended.get_or_insert_with(Instant::now);
            if clean && since.elapsed() >= SEEN {
                return self.download_seen();
            }
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        let name = netshare::short_name(&self.downloading.name).to_string();
        let mut under: Vec<String> = vec![];
        let title = if p.running {
            if !p.waiting.is_empty() {
                under.push(tr!("Waiting for {name}…", name = name).to_string());
            } else if !p.title.is_empty() {
                under.push(p.title.clone());
            }
            tr!("Downloading song {i} of {n}", i = (p.done + 1).min(p.of), n = p.of).to_string()
        } else {
            if !p.error.is_empty() {
                under.push(match p.room {
                    Some((needs, room)) if p.error == download::FULL => {
                        tr!("The songs need {needs}, and this phone has room for {room}.", needs = fix::fmt_bytes(needs as f64), room = fix::fmt_bytes(room as f64)).to_string()
                    }
                    _ => self.reach_error(&name, &p.error),
                });
            }
            if let Some((song, why)) = p.failed.first() {
                under.push(count(p.failed.len(), n_!("1 song could not be saved."), n_!("{n} songs could not be saved.")));
                under.push(format!("{song}: {}", tr_text(why)));
            }
            if p.saved > 0 && self.connlib.is_connected() && p.error.is_empty() {
                under.push(tr!("They are in this phone's own library, which is back after Disconnect.").to_string());
            }
            match (p.saved, p.error.is_empty()) {
                (_, false) => tr!("The download stopped").to_string(),
                (0, _) if p.here > 0 => count(p.here, n_!("1 song is on this phone already"), n_!("{n} songs are on this phone already")),
                (n, _) => count(n, n_!("1 song was saved on this phone"), n_!("{n} songs were saved on this phone")),
            }
        };
        let button = if p.running {
            tr!("Stop")
        } else if p.error.is_empty() || p.left() == 0 {
            tr!("OK")
        } else {
            tr!("Try Again")
        };
        // ---- as high as what it says: a song's title keeps to one line, a sentence does not
        let width = ui.available_width() - 24.0;
        let font = look::title(13.0);
        let button_w = crate::pages::text_width(ui, button, &font) + 26.0;
        let close = !p.running && button != tr!("OK");
        let left = 28.0;
        let wide = width - left - button_w - 8.0 - if close { 36.0 } else { 0.0 };
        let small: FontId = look::text(12.0);
        let lines: Vec<Arc<egui::Galley>> = if p.running {
            under.iter().map(|t| elided(ui, t, small.clone(), pal.secondary, wide)).collect()
        } else {
            under.iter().map(|t| ui.ctx().fonts_mut(|f| f.layout(t.clone(), small.clone(), pal.secondary, wide))).collect()
        };
        let title = elided(ui, &title, look::title(14.0), pal.text, wide);
        let tall = title.size().y + lines.iter().map(|g| g.size().y + 1.0).sum::<f32>();
        let height = (tall + 16.0).max(44.0);
        egui::Panel::top("phone-download")
            .exact_size(height)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| {
                let rect = ui.available_rect_before_wrap();
                icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), vec2(18.0, 18.0)), Icon::Phone, pal.accent);
                let mut y = rect.center().y - tall / 2.0;
                for g in std::iter::once(title).chain(lines) {
                    let h = g.size().y + 1.0;
                    ui.painter().galley(pos2(rect.left() + left, y), g, pal.text);
                    y += h;
                }
                let mut end = rect.right();
                if close {
                    let at = Rect::from_center_size(pos2(end - 14.0, rect.center().y), vec2(36.0, 36.0));
                    let x = ui.interact(at, ui.scope_id().with("download-close"), Sense::click());
                    icons::paint(ui.painter(), Rect::from_center_size(at.center(), vec2(14.0, 14.0)), Icon::Close, pal.secondary);
                    self.phone.hits.push(("download_close", at));
                    if x.clicked() {
                        self.download_seen();
                    }
                    end -= 36.0;
                }
                let at = Rect::from_center_size(pos2(end - button_w / 2.0, rect.center().y), vec2(button_w, 30.0));
                let r = ui.put(at, egui::Button::new(RichText::new(button).font(font).color(pal.text)).corner_radius(CornerRadius::same(15)));
                self.phone.hits.push(("download_button", r.rect));
                if p.running {
                    // how much has come, along the bottom
                    let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 3.0), pos2(rect.right(), rect.bottom() - 1.0));
                    ui.painter().rect_filled(line, CornerRadius::same(1), pal.separator);
                    let done = Rect::from_min_size(line.min, vec2(line.width() * p.part(), line.height()));
                    ui.painter().rect_filled(done, CornerRadius::same(1), pal.accent);
                }
                if r.clicked() {
                    if p.running {
                        if let Some(d) = &self.downloading.all {
                            d.stop();
                        }
                    } else if close {
                        self.download_again();
                    } else {
                        self.download_seen();
                    }
                }
            });
    }

    /// How it ended was seen: the line goes.
    fn download_seen(&mut self) {
        self.downloading.ended = None;
        if let Some(d) = &self.downloading.all {
            d.forget();
        }
    }
}
