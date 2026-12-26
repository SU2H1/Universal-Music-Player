//! 2.6 items 1k and 1l (Rust app only): choosing several songs in a song list and acting on
//! all of them.
//!
//! In every song table (`pages.rs table()`: All Songs, albums, genres, playlists, search
//! results, Folders…) a click chooses a song, Ctrl/Cmd-click adds one or takes it away,
//! Shift-click chooses every song from the last one clicked (with Ctrl/Cmd: added to the
//! others), and Ctrl/Cmd+A chooses the whole list.  The chosen songs are drawn in the
//! selection colour (`Player::selected_songs`; `selected_song` stays the last one clicked,
//! which Enter plays).  A right click on one of several chosen songs opens their menu
//! (`songs_menu()`): Play, Play Next, Add to Queue, Like or Unlike, Add to playlist, Colour
//! Label, Remove from this playlist, Get lyrics…, Properties… (1l: the Properties window for
//! all of them, a field whose songs differ saying "Several values" and only the fields typed
//! into written to every song), Acquire Metadata…, Tag Tools…, Check their quality, Show in
//! folder, Remove from Library and Delete N Songs….  A right click on a song that is not
//! chosen chooses it alone.  The Delete key asks to delete every chosen song, and Esc forgets
//! the choice; another page starts without one.

use std::collections::HashSet;

use egui::Ui;
use realhires::i18n::{self, tr_name};
use realhires::{n_, tr};

use realhires::playerstate::LABEL_COLORS;
use crate::player::{plural, Page, Player};

impl Player {
    /// A click on the song `path` of the list `list` with Ctrl/Cmd (`add`) or Shift (`range`) held.
    pub fn click_song(&mut self, path: &str, list: &[String], add: bool, range: bool) {
        crate::upnext::clear_chosen(&self.ctx); // Up Next's chosen rows are forgotten
        if range {
            let anchor = self
                .song_anchor
                .clone()
                .or_else(|| self.selected_song.clone())
                .and_then(|a| list.iter().position(|p| *p == a));
            let at = list.iter().position(|p| p == path);
            if let (Some(a), Some(b)) = (anchor, at) {
                if !add {
                    self.selected_songs.clear();
                }
                self.selected_songs.extend(list[a.min(b)..=a.max(b)].iter().cloned());
                self.selected_song = Some(path.to_string());
                return;
            }
        }
        if add {
            // the song chosen before by a plain click joins the choice
            if self.selected_songs.is_empty() {
                if let Some(s) = self.selected_song.clone().filter(|s| list.contains(s)) {
                    self.selected_songs.insert(s);
                }
            }
            if !self.selected_songs.remove(path) {
                self.selected_songs.insert(path.to_string());
            }
        } else {
            self.selected_songs.clear();
            self.selected_songs.insert(path.to_string());
        }
        self.selected_song = Some(path.to_string());
        self.song_anchor = Some(path.to_string());
    }

    /// Ctrl/Cmd+A: every song of the list.
    pub fn choose_all_songs(&mut self, list: &[String]) {
        crate::upnext::clear_chosen(&self.ctx);
        self.selected_songs = list.iter().cloned().collect();
        if self.selected_song.as_ref().is_none_or(|s| !list.contains(s)) {
            self.selected_song = list.first().cloned();
        }
    }

    /// Whether the row of `path` is drawn as chosen.
    pub fn song_chosen(&self, path: &str) -> bool {
        if self.selected_songs.is_empty() {
            self.selected_song.as_deref() == Some(path)
        } else {
            self.selected_songs.contains(path)
        }
    }

    /// The chosen songs in the order of `list` (several only when more than one is chosen).
    pub fn chosen_in(&self, list: &[String]) -> Vec<String> {
        if self.selected_songs.len() > 1 {
            list.iter().filter(|p| self.selected_songs.contains(*p)).cloned().collect()
        } else {
            self.selected_song.clone().filter(|s| list.contains(s)).into_iter().collect()
        }
    }

    /// Forget the songs chosen (another page, Esc).
    pub fn forget_chosen_songs(&mut self) {
        self.selected_songs.clear();
        self.song_anchor = None;
    }

    /// 2.6 (1l): the Properties window for several songs: "12 songs", what they share
    /// beneath ("Artist · Album" when every one has the same).
    pub fn edit_songs_info(&mut self, paths: &[String]) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let tracks: Vec<_> = paths.iter().filter_map(|p| self.lib.track(p)).collect();
        let same = |f: &dyn Fn(&realhires::musiclib::Track) -> String| -> Option<String> {
            let first = f(tracks.first()?);
            tracks.iter().all(|t| f(t) == first).then_some(first)
        };
        let sub: Vec<String> = [same(&|t| t.display_artist()), same(&|t| t.display_album())]
            .into_iter()
            .flatten()
            .map(|s| tr_name(&s).to_string())
            .collect();
        self.edit_info(paths.to_vec(), plural(paths.len(), "song"), sub.join(" · "));
    }

    /// The right-click menu of several chosen songs (`paths`, in the list's order; `rows`
    /// the list they stand in).
    pub fn songs_menu(&mut self, ui: &mut Ui, paths: &[String], rows: &[String]) {
        let n = paths.len();
        // APK 1.2: what a phone's menus leave out (no colour labels, add-ons, Tag Tools, Convert,
        // Burn, quality check or file manager there: the user's rules of 2026-12-14)
        let phone = crate::phone::is_phone(ui.ctx());
        ui.label(egui::RichText::new(tr!("{n} songs chosen", n = realhires::stats::thousands(n as i64))).weak());
        ui.separator();
        if ui.button(tr!("Play")).clicked() {
            self.play_list(paths.to_vec(), paths.first().map(String::as_str), tr!("Chosen songs"));
            ui.close();
        }
        if ui.button(tr!("Play Next")).clicked() {
            self.queue_songs(paths, true);
            ui.close();
        }
        if ui.button(tr!("Add to Queue")).clicked() {
            self.queue_songs(paths, false);
            ui.close();
        }
        ui.separator();
        // Like: every one of them (Unlike when every one is liked already)
        let all_liked = paths.iter().all(|p| self.state.is_liked(p));
        if ui.button(if all_liked { tr!("Unlike") } else { tr!("Like") }).clicked() {
            for p in paths {
                self.state.set_liked(p, !all_liked);
            }
            self.likes_gen += 1;
            self.save_state();
            self.shuffle_adapts(None); // 2.39
            ui.close();
        }
        ui.menu_button(tr!("Add to playlist"), |ui| {
            let lists: Vec<(String, String)> = self.state.playlists.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
            for (id, name) in lists {
                if ui.button(name).clicked() {
                    self.add_to_playlist(&id, paths);
                    ui.close();
                }
            }
            if !self.state.playlists.is_empty() {
                ui.separator();
            }
            if ui.button(tr!("New Playlist…")).clicked() {
                self.ask_name(tr!("New Playlist"), tr!("New Playlist"), crate::player::NameAction::NewPlaylist(paths.to_vec()));
                ui.close();
            }
        });
        if self.connlib.is_connected() {
            self.mood_menu(ui, paths); // 2.58: saved there
            // 2.16: another computer's library in use: liked and put in playlists there
            if let Some(id) = self.table_playlist.clone() {
                ui.separator();
                if ui.button(tr!("Remove from this playlist")).clicked() {
                    self.state.remove_from_playlist(&id, paths);
                    self.save_state();
                    self.forget_chosen_songs();
                    ui.close();
                }
            }
            self.audiobook_item(ui, paths); // 2.59
            self.menu_elsewhere(ui);
            return;
        }
        if !phone {
        ui.menu_button(tr!("Colour Label"), |ui| {
            for (name, hex) in LABEL_COLORS {
                if ui.button(i18n::tr(name)).clicked() {
                    for p in paths {
                        self.state.set_label("song", p, Some(hex));
                    }
                    self.save_state();
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(tr!("None")).clicked() {
                for p in paths {
                    self.state.set_label("song", p, None);
                }
                self.save_state();
                ui.close();
            }
        });
        }
        self.mood_menu(ui, paths); // 2.6 (1am): Add to Mood, Remove from this mood
        if !phone {
            self.addon_menu(ui, paths); // 2.7 (item 6): the add-ons' commands
        }
        if let Some(id) = self.table_playlist.clone() {
            ui.separator();
            if ui.button(tr!("Remove from this playlist")).clicked() {
                self.state.remove_from_playlist(&id, paths);
                self.save_state();
                self.forget_chosen_songs();
                ui.close();
            }
        }
        ui.separator();
        if ui.button(tr!("Get lyrics…")).clicked() {
            self.get_lyrics(paths.to_vec());
            ui.close();
        }
        // 2.28 (the user's ask): every chosen song marked instrumental at once (or, all marked
        // already, the marks taken off), and Add to / Remove from Audiobooks
        if ui.add_enabled(self.instrumental_rx.is_none(), egui::Button::new(tr!("Mark as Instrumental"))).clicked() {
            self.mark_songs_instrumental(paths.to_vec(), false);
            ui.close();
        }
        self.audiobook_item(ui, paths);
        // 2.6 (1l): one Properties window for all of them
        if ui.add_enabled(self.edit_info.is_none(), egui::Button::new(tr!("Properties…"))).clicked() {
            self.edit_songs_info(paths);
            ui.close();
        }
        if ui.add_enabled(self.mb_win.is_none(), egui::Button::new(tr!("Acquire Metadata…"))).clicked() {
            self.open_musicbrainz(paths.to_vec(), false, plural(n, "song"), String::new());
            ui.close();
        }
        if !phone && ui.add_enabled(self.tagtools.is_none(), egui::Button::new(tr!("Tag Tools…"))).clicked() {
            self.tag_tools(paths.to_vec(), plural(n, "song"), rows);
            ui.close();
        }
        self.replaygain_entry(ui, paths, &plural(n, "song")); // 2.18 (item 5)
        if !phone {
            self.convert_entry(ui, paths, &plural(n, "song")); // 2.19 (item 4)
            self.burn_entry(ui, paths, &plural(n, "song")); // 2.27 (item 3b)
        }
        if !phone && ui.button(tr!("Check their quality")).clicked() {
            self.scanner.clear();
            for p in paths {
                self.scanner.add_source(p);
            }
            self.scanner.start_scan(None, false);
            self.go(Page::Quality);
            ui.close();
        }
        if !phone && ui.button(tr!("Show in folder")).clicked() {
            // each folder once
            let mut seen = HashSet::new();
            for p in paths {
                if seen.insert(realhires::paths::parent(p)) {
                    crate::style::reveal_in_file_manager(p);
                }
                if seen.len() >= 5 {
                    break; // never a wall of windows
                }
            }
            ui.close();
        }
        ui.separator();
        if ui.button(tr!("Remove from Library")).clicked() {
            self.remove_from_library(paths);
            self.forget_chosen_songs();
            ui.close();
        }
        let delete = i18n::fill(i18n::tr(n_!("Delete {n} Songs…")), &[("n", realhires::stats::thousands(n as i64))]);
        if ui.add_enabled(!self.delete_busy(), egui::Button::new(delete)).clicked() {
            self.ask_delete(paths, None);
            ui.close();
        }
    }
}
