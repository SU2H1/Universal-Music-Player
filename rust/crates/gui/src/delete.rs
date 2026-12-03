//! Deleting songs and Remove from Library (2.6, item 1ab; Python `player_delete.py`).
//!
//! Delete Song… and Delete Album… (the song and album menus, the Delete key in a song list)
//! ask first (`ConfirmAction::DeleteSongs`, naming the songs), then move the files to the
//! Recycle Bin or Trash in a thread (`trash::delete_songs()`: each song with its own lyrics
//! files, then a song folder left empty; a song the engine holds is let go of through
//! `embed::retrying()`). Before that the songs leave Up Next and the queue, and when the song
//! playing or paused is one of them, playback moves on to the next song. Afterwards the
//! library forgets the songs (`Library::forget()`, every table but the play history), their
//! likes, dislikes and colour labels go (`PlayerState::forget_song()`), and playlists show
//! them as missing. Songs the system refused are named in a short message.
//!
//! Remove from Library keeps the file and hides the song (`Library::hide()`, the table
//! `hidden` of library.sqlite, shared with the Python app); Settings → Library lists the
//! hidden songs, each with Bring Back.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc;

use egui::{RichText, Ui};
use realhires::musiclib::Track;
use realhires::trash::{self, DeleteOutcome};
use realhires::{i18n::tr_text, tr};

use crate::look::Palette;
use crate::player::{ConfirmAction, LibView, NowPlaying, Player};

/// Songs named in a question or a message, then "and N more".
pub const NAMES_SHOWN: usize = 10;
/// Hidden songs listed in Settings → Library, then "and N more".
pub const HIDDEN_SHOWN: usize = 50;

/// A deletion running in its thread: its outcome, and the songs' names for the message.
pub struct DeleteJob {
    rx: mpsc::Receiver<DeleteOutcome>,
    lines: HashMap<String, String>,
}

/// The Recycle Bin (Windows) or the Trash, translated.
pub fn bin_text() -> String {
    if trash::bin_name() == trash::RECYCLE_BIN {
        tr!("Recycle Bin").to_string()
    } else {
        tr!("Trash").to_string()
    }
}

/// A song as the questions and Settings name it: “Title” — Artist.
pub fn song_line(t: &Track) -> String {
    if t.artist.is_empty() && t.album_artist.is_empty() {
        format!("“{}”", t.display_title())
    } else {
        format!("“{}” — {}", t.display_title(), t.display_artist())
    }
}

fn name_lines(lines: &[String]) -> String {
    let mut shown: Vec<String> = lines.iter().take(NAMES_SHOWN).cloned().collect();
    if lines.len() > NAMES_SHOWN {
        shown.push(tr!("and {n} more", n = realhires::stats::thousands((lines.len() - NAMES_SHOWN) as i64)));
    }
    shown.join("\n")
}

/// (title, text) of the question Delete Song… / Delete Album… asks (Python `question`).
pub fn question(tracks: &[Track], album: Option<&str>) -> (String, String) {
    let bin = bin_text();
    let names = || name_lines(&tracks.iter().map(song_line).collect::<Vec<_>>());
    if let Some(album) = album {
        let first = tr!(
            "Move {songs} of “{album}” to the {bin}?",
            songs = crate::player::plural(tracks.len(), "song"),
            album = album,
            bin = bin
        );
        let last = tr!(
            "Their own lyrics files go with them, and the album's folder too when nothing else is left in it. You can \
             put them back from the {bin}.",
            bin = bin
        );
        return (tr!("Delete Album").to_string(), format!("{first}\n\n{}\n\n{last}", names()));
    }
    if tracks.len() == 1 {
        let first = tr!("Move {song} to the {bin}?", song = song_line(&tracks[0]), bin = bin);
        let last = tr!("Its own lyrics files go with it. You can put it back from the {bin}.", bin = bin);
        return (tr!("Delete Song").to_string(), format!("{first}\n\n{last}"));
    }
    let first = tr!("Move {songs} to the {bin}?", songs = crate::player::plural(tracks.len(), "song"), bin = bin);
    let last = tr!("Their own lyrics files go with them. You can put them back from the {bin}.", bin = bin);
    (tr!("Delete Songs").to_string(), format!("{first}\n\n{}\n\n{last}", names()))
}

/// The message naming the songs the system did not move (Python `refused_text`).
pub fn refused_text(refused: &[(String, String)], lines: &HashMap<String, String>) -> String {
    let head = tr!("These songs could not be moved to the {bin}, so they stay where they are:", bin = bin_text());
    let rows: Vec<String> = refused
        .iter()
        .map(|(p, why)| {
            let name = lines.get(p).cloned().unwrap_or_else(|| realhires::paths::file_name(p));
            format!("{name}: {}", tr_text(why))
        })
        .collect();
    format!("{head}\n\n{}", name_lines(&rows))
}

impl Player {
    /// The songs among `paths` whose files are there to be deleted.
    pub fn deletable(&self, paths: &[String]) -> Vec<Track> {
        let mut seen = HashSet::new();
        paths
            .iter()
            .filter(|p| seen.insert(p.as_str()) && std::fs::symlink_metadata(p.as_str()).is_ok())
            .map(|p| self.lib.track(p).cloned().unwrap_or_else(|| Track { path: p.clone(), ..Default::default() }))
            .collect()
    }

    pub fn delete_busy(&self) -> bool {
        self.delete_job.is_some()
    }

    /// Delete Song… / Delete Album… (`album`: its title): the question first.
    pub fn ask_delete(&mut self, paths: &[String], album: Option<&str>) {
        let tracks = self.deletable(paths);
        if tracks.is_empty() || self.delete_busy() {
            return;
        }
        let (title, text) = question(&tracks, album);
        self.confirm = Some(ConfirmAction::DeleteSongs { title, text, paths: tracks.into_iter().map(|t| t.path).collect() });
    }

    /// The question was answered: move the songs to the Recycle Bin or Trash in a thread.
    pub fn delete_songs(&mut self, paths: Vec<String>) -> bool {
        let tracks = self.deletable(&paths);
        if tracks.is_empty() || self.delete_busy() {
            return false;
        }
        let lines: HashMap<String, String> = tracks.iter().map(|t| (t.path.clone(), song_line(t))).collect();
        let paths: Vec<String> = tracks.into_iter().map(|t| t.path).collect();
        self.leave_queue(&paths);
        let roots = self.scanner.cfg.library_folders.clone();
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("delete-songs".into())
            .spawn(move || {
                let _ = tx.send(trash::delete_songs(&paths, &roots));
                ctx.request_repaint();
            })
            .expect("delete thread");
        self.delete_job = Some(DeleteJob { rx, lines });
        true
    }

    /// Songs leave Up Next and the queue; when the song playing or paused is one of them,
    /// the player lets go of it and moves on to the next song (playing when it was
    /// playing, else ready at its start), or stops when none is left.
    pub fn leave_queue(&mut self, paths: &[String]) {
        let gone: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let current = self.now.as_ref().map(|n| n.path.clone());
        if current.as_deref().is_some_and(|c| gone.contains(c)) {
            let playing = self.is_playing();
            self.flush_listening();
            let mut next = None;
            if let Some(q) = self.queue.as_mut() {
                q.forget(paths);
                next = q.next(false);
                q.forget(paths);
            }
            match next.filter(|n| !gone.contains(n.as_str()) && self.lib.by_path.contains_key(n)) {
                Some(n) if playing => self.play_path(&n),
                Some(n) => {
                    let song = crate::player::song_of(self.lib.track(&n));
                    let token = self.engine.cue(&n, 0.0, song);
                    self.now = Some(NowPlaying { token, path: n.clone(), active: true });
                    self.state.last_path = n;
                    self.state.last_position = 0.0;
                    self.state_dirty = true;
                    self.update_next();
                }
                None => {
                    self.engine.stop();
                    self.now = None;
                    self.update_next();
                }
            }
            return;
        }
        if let Some(q) = self.queue.as_mut() {
            if q.forget(paths) > 0 {
                self.update_next();
            }
        }
    }

    /// The pages and the queue go on without these songs (the index already has); a deleted
    /// song's mood kept in memory goes too (a hidden one's stays for its return).
    fn forget_tracks(&mut self, paths: &[String], deleted: bool) {
        let gone: HashSet<&str> = paths.iter().map(String::as_str).collect();
        if let Some(q) = self.queue.as_mut() {
            q.forget(paths);
        }
        let tracks: Vec<Track> = self.lib.tracks.iter().filter(|t| !gone.contains(t.path.as_str())).cloned().collect();
        self.lib = LibView::new(tracks);
        self.covers.library_changed(&self.lib.albums);
        if let Some(q) = self.queue.as_mut() {
            q.set_library(self.lib.songs.clone());
        }
        if self.library_status().is_some() {
            self.lib_again = true; // an update that read the index before keeps nothing of them
        }
        if self.selected_song.as_deref().is_some_and(|s| gone.contains(s)) {
            self.selected_song = None;
        }
        if deleted && gone.iter().any(|p| self.moods.map.contains_key(*p)) {
            // the songs' moods kept in memory (the index has forgotten them already)
            let mut map = (*self.moods.map).clone();
            map.retain(|p, _| !gone.contains(p.as_str()));
            self.moods.map = std::sync::Arc::new(map);
        }
        if self.now.is_some() {
            self.update_next();
        }
        self.history_gen += 1; // For You, Your Stats and Most Played: the songs left
        self.likes_gen += 1;
    }

    /// Each frame: a deletion that has ended.
    pub fn poll_delete(&mut self) {
        let Some(job) = &self.delete_job else { return };
        let Ok(res) = job.rx.try_recv() else { return };
        let job = self.delete_job.take().unwrap();
        if !res.moved.is_empty() {
            if let Some(h) = &self.history {
                h.forget(&res.moved);
            }
            self.reload_hidden();
            let mut changed = false;
            for p in &res.moved {
                changed |= self.state.forget_song(p);
            }
            if changed {
                self.save_state();
            }
            self.forget_tracks(&res.moved, true);
        }
        if !res.refused.is_empty() {
            self.confirm = Some(ConfirmAction::Notice { title: tr!("Delete Songs").to_string(), text: refused_text(&res.refused, &job.lines) });
        }
        self.delete_last = Some(res);
    }

    /// Remove from Library: the files stay, the songs are hidden from the player until
    /// Settings → Library brings them back. Returns how many songs were hidden.
    pub fn remove_from_library(&mut self, paths: &[String]) -> usize {
        let paths: Vec<String> = paths.iter().filter(|p| self.lib.by_path.contains_key(*p)).cloned().collect();
        if paths.is_empty() {
            return 0;
        }
        self.leave_queue(&paths);
        if let Some(h) = &self.history {
            h.hide(&paths, None);
        }
        self.reload_hidden();
        self.forget_tracks(&paths, false);
        paths.len()
    }

    /// Settings → Library's Bring Back: the songs are shown again (the library is read
    /// again; the index still has them).
    pub fn bring_back(&mut self, paths: &[String]) -> usize {
        let n = self.history.as_ref().map(|h| h.unhide(paths)).unwrap_or(0);
        self.reload_hidden();
        if n > 0 {
            self.update_library();
        }
        n
    }

    /// The hidden list again, from the index.
    pub fn reload_hidden(&mut self) {
        let songs = self.history.as_ref().map(|h| h.hidden()).unwrap_or_default();
        self.hidden = songs.iter().map(|t| t.path.clone()).collect();
        self.hidden_songs = songs;
    }

    /// Settings → Library: the hidden songs (Remove from Library), each with Bring Back.
    pub fn hidden_settings_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(12.0);
        ui.label(RichText::new(tr!("Hidden songs")).strong().size(16.0).color(pal.text));
        ui.label(
            RichText::new(tr!(
                "Songs taken out with Remove from Library. Their files stay where they are; Bring Back shows a song in \
                 the player again."
            ))
            .color(pal.secondary),
        );
        self.hidden_rects.clear();
        if self.hidden_songs.is_empty() {
            ui.label(RichText::new(tr!("No songs are hidden.")).color(pal.secondary));
            return;
        }
        let mut back: Vec<String> = vec![];
        for t in self.hidden_songs.iter().take(HIDDEN_SHOWN) {
            ui.horizontal_wrapped(|ui| {
                let r = ui.button(tr!("Bring Back"));
                self.hidden_rects.push((t.path.clone(), r.rect));
                if r.clicked() {
                    back.push(t.path.clone());
                }
                let text = if t.title.is_empty() && t.artist.is_empty() { t.path.clone() } else { song_line(t) };
                ui.label(RichText::new(text).color(pal.text));
            });
        }
        if self.hidden_songs.len() > HIDDEN_SHOWN {
            let more = realhires::stats::thousands((self.hidden_songs.len() - HIDDEN_SHOWN) as i64);
            ui.label(RichText::new(tr!("and {n} more", n = more)).color(pal.secondary));
        }
        if self.hidden_songs.len() > 1 && ui.button(tr!("Bring All Back")).clicked() {
            back = self.hidden_songs.iter().map(|t| t.path.clone()).collect();
        }
        if !back.is_empty() {
            self.bring_back(&back);
        }
    }
}
