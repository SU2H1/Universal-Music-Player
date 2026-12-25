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
//! The question has a checkbox under its text, "Delete the files permanently (skip the
//! Trash)" (Rust app only), unticked each time it opens: ticked, the text says that the
//! files cannot be recovered, the button reads Delete Permanently, and the same files and
//! folders are removed for good (`trash::How::Permanent`) instead of going to the Trash.
//!
//! Remove from Library keeps the file and hides the song (`Library::hide()`, the table
//! `hidden` of library.sqlite, shared with the Python app); Settings → Library lists the
//! hidden songs, each with Bring Back.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc;

use egui::{RichText, Ui};
use realhires::musiclib::Track;
use realhires::trash::{self, DeleteOutcome, How};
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

/// The checkbox under the question: delete the files for good instead.
pub fn permanent_label() -> String {
    tr!("Delete the files permanently (skip the {bin})", bin = bin_text())
}

/// The button of the question while the checkbox is ticked.
pub fn permanent_button() -> &'static str {
    tr!("Delete Permanently")
}

/// (title, text) of the question Delete Song… / Delete Album… asks (Python `question`);
/// with `How::Permanent` the text the question shows while its checkbox is ticked, which
/// ends with the warning that the files cannot be recovered (Rust app only).
pub fn question(tracks: &[Track], album: Option<&str>, how: How) -> (String, String) {
    if how == How::Permanent {
        return permanent_question(tracks, album);
    }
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

fn permanent_question(tracks: &[Track], album: Option<&str>) -> (String, String) {
    let warning = tr!("The files do not go to the {bin}: once deleted, they cannot be recovered.", bin = bin_text());
    let names = || name_lines(&tracks.iter().map(song_line).collect::<Vec<_>>());
    let songs = || crate::player::plural(tracks.len(), "song");
    if let Some(album) = album {
        let first = tr!("Delete {songs} of “{album}” permanently?", songs = songs(), album = album);
        let last = tr!(
            "Their own lyrics files are deleted with them, and the album's folder too when nothing else is left in it."
        );
        return (tr!("Delete Album").to_string(), format!("{first}\n\n{}\n\n{last}\n\n{warning}", names()));
    }
    if tracks.len() == 1 {
        let first = tr!("Delete {song} permanently?", song = song_line(&tracks[0]));
        let last = tr!("Its own lyrics files are deleted with it.");
        return (tr!("Delete Song").to_string(), format!("{first}\n\n{last}\n\n{warning}"));
    }
    let first = tr!("Delete {songs} permanently?", songs = songs());
    let last = tr!("Their own lyrics files are deleted with them.");
    (tr!("Delete Songs").to_string(), format!("{first}\n\n{}\n\n{last}\n\n{warning}", names()))
}

/// The message naming the songs the system did not move or delete (Python `refused_text`).
pub fn refused_text(refused: &[(String, String)], lines: &HashMap<String, String>, how: How) -> String {
    let head = match how {
        How::Trash => tr!("These songs could not be moved to the {bin}, so they stay where they are:", bin = bin_text()),
        How::Permanent => tr!("These songs could not be deleted, so they stay where they are:").to_string(),
    };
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

    /// Delete Song… / Delete Album… (`album`: its title): the question first, its
    /// "Delete the files permanently" checkbox unticked (never remembered).
    pub fn ask_delete(&mut self, paths: &[String], album: Option<&str>) {
        if self.files_elsewhere() {
            return; // 2.16: the songs of another computer's library are changed there
        }
        let tracks = self.deletable(paths);
        if tracks.is_empty() || self.delete_busy() {
            return;
        }
        let (title, text) = question(&tracks, album, How::Trash);
        let (_, permanent_text) = question(&tracks, album, How::Permanent);
        let paths = tracks.into_iter().map(|t| t.path).collect();
        self.confirm = Some(ConfirmAction::DeleteSongs { title, text, permanent_text, paths, permanent: false });
    }

    /// The question was answered: move the songs to the Recycle Bin or Trash, or delete
    /// them for good (`How::Permanent`), in a thread.
    pub fn delete_songs(&mut self, paths: Vec<String>, how: How) -> bool {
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
                let _ = tx.send(trash::delete_songs(&paths, &roots, how));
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
        self.lib = LibView::new(tracks).keeping(&mut self.lib).hiding(&self.state.hidden_albums);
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
        self.selected_songs.retain(|s| !gone.contains(s.as_str())); // 2.6 (1k)
        self.scanner.lyrics_missing.retain(|s| !gone.contains(s.as_str())); // 2.6 (1s)
        self.phone.wave.forget(&gone); // (Android 1.3.0)
        self.phones.forget(&gone); // 2.43
        if deleted {
            crate::checked::forget(&gone); // 2.50.4
        }
        if deleted && gone.iter().any(|p| self.moods.analysed.contains_key(*p)) {
            // the songs' moods kept in memory (the index has forgotten them already)
            let mut map = (*self.moods.analysed).clone();
            map.retain(|p, _| !gone.contains(p.as_str()));
            self.moods.analysed = std::sync::Arc::new(map);
            self.moods_changed(); // (2.6, 1am: the moods as shown, with the user's choices)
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
            let text = refused_text(&res.refused, &job.lines, res.how);
            self.confirm = Some(ConfirmAction::Notice { title: tr!("Delete Songs").to_string(), text });
        }
        self.delete_last = Some(res);
    }

    /// Remove from Library: the files stay, the songs are hidden from the player until
    /// Settings → Library brings them back. Returns how many songs were hidden.
    pub fn remove_from_library(&mut self, paths: &[String]) -> usize {
        if self.files_elsewhere() {
            return 0; // 2.16: the songs of another computer's library are changed there
        }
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
        if self.hidden_songs.len() > 1 && crate::pages::setting_actions(ui, |ui| crate::pages::setting_button(ui, tr!("Bring All Back"), true)).clicked() {
            back = self.hidden_songs.iter().map(|t| t.path.clone()).collect();
        }
        if !back.is_empty() {
            self.bring_back(&back);
        }
    }
}

#[cfg(test)]
mod tests {
    //! Delete Song… with "Delete the files permanently" (2.6, Rust app only), headlessly in a
    //! 1024 x 768 window (the CI runners' screens), in English and once in Japanese.
    use super::*;
    use crate::player::Page;
    use egui::{pos2, vec2, Event, Pos2, Rect};
    use realhires::i18n;
    use realhires::musiclib::{self, Library};
    use realhires::playerstate;
    use realhires::settings::Settings;
    use std::path::Path;
    use std::process::Command;
    use std::time::{Duration, Instant};

    const W: f32 = 1024.0;
    const H: f32 = 768.0;

    fn song(dir: &Path, album: &str, title: &str, n: u32, secs: f64) -> String {
        let d = dir.join(album);
        std::fs::create_dir_all(&d).unwrap();
        let out = d.join(format!("{n:02} {title}.flac")).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=8000:duration={secs}", 300 + 40 * n);
        let meta = [format!("title={title}"), "artist=The Example Band".to_string(), format!("album={album}"), format!("track={n}")];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        realhires::paths::abspath(&out)
    }

    /// One frame of the 1024 x 768 window with these events: every text drawn and where,
    /// in drawing order (menus and windows after the page).
    fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))),
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| p.ui(ui));
        let mut v = vec![];
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
        out.drop_without_applying_deltas();
        v
    }

    /// A few frames (a new window takes some to reach its size), then the last one's texts.
    fn texts(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
        for _ in 0..3 {
            run(ctx, p, vec![]);
        }
        run(ctx, p, vec![])
    }

    fn names(t: &[(String, Rect)]) -> Vec<&str> {
        t.iter().map(|(s, _)| s.as_str()).collect()
    }

    fn count(t: &[(String, Rect)], s: &str) -> usize {
        t.iter().filter(|(x, _)| x == s).count()
    }

    /// Where the last text `s` was drawn.
    fn last(t: &[(String, Rect)], s: &str) -> Rect {
        t.iter().rev().find(|(x, _)| x == s).unwrap_or_else(|| panic!("no {s:?} in {:?}", names(t))).1
    }

    /// The song's row on the page (not the sidebar's or the playback bar's texts).
    fn row(p: &Player, t: &[(String, Rect)], title: &str) -> Pos2 {
        let side = p.layout_ui.sidebar_rect.expect("the sidebar");
        let (top, bottom) = if p.state.layout.bar_bottom() { (0.0, H - 70.0) } else { (70.0, H) };
        t.iter()
            .filter(|(s, r)| {
                s == title
                    && (r.left() >= side.right() || r.right() <= side.left())
                    && r.top() >= top
                    && r.bottom() <= bottom
            })
            .map(|(_, r)| r.center())
            .next()
            .unwrap_or_else(|| panic!("no row {title:?} in {:?}", names(t)))
    }

    fn click_with(ctx: &egui::Context, p: &mut Player, at: Pos2, button: egui::PointerButton) {
        run(ctx, p, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run(ctx, p, vec![Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() }]);
        }
    }

    fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        click_with(ctx, p, at, egui::PointerButton::Primary);
        run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}");
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn permanent(p: &Player) -> Option<bool> {
        match &p.confirm {
            Some(ConfirmAction::DeleteSongs { permanent, .. }) => Some(*permanent),
            _ => None,
        }
    }

    /// Open the song menu of `title` on its album's page and choose Delete Song…: the
    /// question with its checkbox unticked; tick it: the warning and Delete Permanently
    /// (inside the screen), the Trash's button text gone; returns where that button is.
    fn ask_and_tick(ctx: &egui::Context, p: &mut Player, album: &str, title: &str) -> Pos2 {
        let key = p.lib.albums.iter().find(|a| a.title == album).map(|a| a.key.clone()).expect("the album");
        p.go(Page::Album(key));
        let t = texts(ctx, p);
        let at = row(p, &t, title);
        click_with(ctx, p, at, egui::PointerButton::Secondary);
        let t = texts(ctx, p);
        click(ctx, p, last(&t, tr!("Delete Song…")).center());
        assert_eq!(permanent(p), Some(false), "the checkbox starts unticked");
        let t = texts(ctx, p);
        let label = permanent_label();
        let warning = tr!("The files do not go to the {bin}: once deleted, they cannot be recovered.", bin = bin_text());
        let delete = count(&t, tr!("Delete"));
        assert!(delete >= 1 && count(&t, permanent_button()) == 0, "{:?}", names(&t));
        assert!(!t.iter().any(|(s, _)| s.contains(&warning)), "no warning while unticked");
        let question = t.iter().find(|(s, _)| s.contains(title) && s.contains(&bin_text())).expect("the question");
        assert!(!question.0.contains(&warning));
        let check = last(&t, &label);
        assert!(check.top() > question.1.bottom() - 1.0, "the checkbox is under the text: {check:?} {:?}", question.1);
        click(ctx, p, check.center());
        assert_eq!(permanent(p), Some(true), "ticked");
        let t = texts(ctx, p);
        let text = t.iter().find(|(s, _)| s.contains(title) && s.contains(&warning)).unwrap_or_else(|| panic!("{:?}", names(&t)));
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H));
        let button = last(&t, permanent_button());
        assert!(screen.contains_rect(text.1) && screen.contains_rect(button), "{:?} {button:?}", text.1);
        assert_eq!(count(&t, tr!("Delete")), delete - 1, "the button reads Delete Permanently: {:?}", names(&t));
        assert!(screen.contains_rect(last(&t, &label)));
        button.center()
    }

    #[test]
    fn delete_26_permanent_delete_song_skips_the_trash_in_english_and_japanese() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-player-delete26-permanent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        let bin = tmp.join("trash");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(trash::TRASH_ENV, &bin);
        let neon = song(&music, "Night Drive", "Neon Streets", 1, 3.0);
        let midnight = song(&music, "Night Drive", "Midnight Signal", 2, 8.0);
        let exit = song(&music, "Night Drive", "Last Exit", 3, 8.0);
        let quiet = song(&music, "Quiet Room", "Quiet One", 1, 1.0);
        let lrc = realhires::lyrics::sidecar(&midnight, ".lrc");
        std::fs::write(&lrc, "[00:00.50] A line\n").unwrap();
        let cover = music.join("Night Drive").join("cover.jpg");
        std::fs::write(&cover, b"not a picture").unwrap();
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 4 && !p.library_updating());
        p.toggle_like(&midnight);
        let night: Vec<String> = [&neon, &midnight, &exit].iter().map(|s| s.to_string()).collect();
        p.play_list(night, Some(&midnight), "Night Drive");
        run_until(&ctx, &mut p, "the song playing", |p| p.engine.position().unwrap_or(0.0) > 0.5);

        // the song playing: Delete Song…, ticked, Delete Permanently
        let button = ask_and_tick(&ctx, &mut p, "Night Drive", "Midnight Signal");
        click(&ctx, &mut p, button);
        assert!(p.confirm.is_none());
        assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(exit.clone()), "the player moved on");
        run_until(&ctx, &mut p, "the deletion", |p| p.delete_last.is_some());
        let out = p.delete_last.take().unwrap();
        assert_eq!(out.how, trash::How::Permanent);
        assert_eq!((out.moved, out.sidecars, out.refused), (vec![midnight.clone()], vec![lrc.clone()], vec![]));
        assert!(!Path::new(&midnight).exists() && !Path::new(&lrc).exists());
        assert!(cover.exists() && Path::new(&neon).exists(), "the cover and the other songs stay");
        assert!(!bin.exists(), "nothing went to the test trash");
        assert!(p.lib.track(&midnight).is_none() && !p.state.is_liked(&midnight));
        assert!(Library::open(None).unwrap().tracks().iter().all(|t| t.path != midnight));

        // the Delete key on a song chosen in the list asks with the same checkbox, unticked
        // again: never remembered (Esc: nothing happens)
        let key = |k| Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
        let t = texts(&ctx, &mut p);
        let at = row(&p, &t, "Neon Streets");
        click(&ctx, &mut p, at);
        assert_eq!(p.selected_song.as_deref(), Some(neon.as_str()));
        run(&ctx, &mut p, vec![key(egui::Key::Delete)]);
        assert_eq!(permanent(&p), Some(false));
        let t = texts(&ctx, &mut p);
        assert!(count(&t, &permanent_label()) == 1 && count(&t, permanent_button()) == 0, "{:?}", names(&t));
        run(&ctx, &mut p, vec![key(egui::Key::Escape)]);
        run(&ctx, &mut p, vec![]);
        assert!(p.confirm.is_none() && Path::new(&neon).exists());

        // in Japanese: the last song of a folder of the library, which goes for good too
        i18n::set_thread_language("ja");
        assert_eq!(permanent_label(), format!("ファイルを完全に削除する（{}に入れない）", bin_text()));
        assert_eq!(permanent_button(), "完全に削除");
        let button = ask_and_tick(&ctx, &mut p, "Quiet Room", "Quiet One");
        click(&ctx, &mut p, button);
        run_until(&ctx, &mut p, "the deletion in Japanese", |p| p.delete_last.is_some());
        let out = p.delete_last.take().unwrap();
        let folder = realhires::paths::parent(&quiet);
        assert_eq!((out.how, out.moved, out.folders), (trash::How::Permanent, vec![quiet.clone()], vec![folder.clone()]));
        assert!(!Path::new(&folder).exists() && music.is_dir());
        assert!(!bin.exists(), "nothing went to the test trash");
        let refused = refused_text(&[(quiet.clone(), "x".into())], &HashMap::new(), trash::How::Permanent);
        assert!(refused.starts_with("次の曲は削除できなかったため"), "{refused}");
        i18n::set_thread_language("en");
        std::env::remove_var(trash::TRASH_ENV);
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
