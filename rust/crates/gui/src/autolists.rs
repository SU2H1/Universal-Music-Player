//! Audiobooks and the Instrumental playlist (2.28, the user's asks of 2026-12-10: "be able
//! to label songs as audio books", kept "removed from normal playlist" with their "own
//! section for library", out of mixes and shuffling too; "make automatic instrumental only
//! playlist and audiobook playlist"; several chosen songs marked at once).
//!
//! - A song is an audiobook when its genre or file type makes it one (`rail::is_audiobook()`:
//!   an `.m4b` file, or the genre Audiobook or Spoken Word), unless the user took it out, or
//!   when the user added it: Add to Audiobooks / Remove from Audiobooks in the menus of a
//!   song and of several chosen songs (`PlayerState::audiobooks`, kept for every profile).
//! - The audiobooks have their own page, Audiobooks (the Library page and the sidebar's
//!   Library heading; Mainstream's Library chips call it Audiobook), and are left out of
//!   All Songs, the For You mixes and the month's playlist, the Moods pages and Play or
//!   shuffle of the whole library.  Albums, artists, genres, playlists and search still
//!   show them.
//! - Instrumental is an automatic playlist (the Playlists heading): every song with
//!   LRCGET's instrumental mark (Mark as Instrumental, or LRCLIB's answer).  The marks are
//!   read in a thread once the page or its count is wanted, then kept up to date from the
//!   lyrics saved or taken off (`App::lyrics_touched`).
//! - 2.59.1: while another computer's library is in use, its songs' marks come from that
//!   computer (`connlib::Marks`), which reads them once a device asked for its library; from an
//!   older version, song by song with the lyrics (`connlyrics.rs`).

use std::collections::HashSet;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use egui::{RichText, Ui};
use realhires::connlib::Marks;
use realhires::i18n;
use realhires::musiclib::{self, Track};
use realhires::netshare::short_name;
use realhires::tr;
use realhires::upnp::is_network_path;

use crate::connlib::Told;
use crate::icons::Icon;
use crate::look::Palette;
use crate::pagesearch::of_count;
use crate::player::Player;
use crate::pages::pill;

/// What `autolists.rs` keeps between frames.
#[derive(Default)]
pub struct AutoLists {
    /// counts changes of the audiobooks and of the songs marked instrumental (part of the
    /// key of every sorted song list, `Player::cached_list()`)
    pub gen: u64,
    /// the library without its audiobooks, for (library, `gen`); None while it has none
    music: Option<((u64, u64), Option<Arc<Vec<Track>>>)>,
    /// the songs marked instrumental
    pub instrumental: Arc<HashSet<String>>,
    /// the songs whose lyrics were read for the mark
    checked: HashSet<String>,
    /// the marks of the songs not checked yet, read in a thread
    rx: Option<Receiver<Vec<(String, bool)>>>,
    /// the Instrumental page or its count was wanted (the marks are read only then)
    wanted: bool,
    /// the library the songs to check were taken from last
    seen: Option<u64>,
    /// issue #13 item 35: the songs marked instrumental while Leave out instrumental songs is on
    /// (else none), and the (setting, `gen`) they are from: the queue passes over them
    left_out: Arc<HashSet<String>>,
    left_out_for: Option<(bool, u64)>,
    /// the library without its audiobooks and those songs, for (library, `gen`)
    mixable: Option<((u64, u64), Arc<Vec<Track>>)>,
    /// 2.30 (issue #13 1bm): the albums of the audiobooks, for (library, `gen`)
    book_albums: Option<((u64, u64), Vec<usize>)>,
}

/// Whether `path`'s lyrics are LRCGET's instrumental mark.
fn marked(path: &str) -> bool {
    matches!(realhires::lyrics::read_lyrics_file(path), Some((realhires::lyrics::Status::Instrumental, _, _)))
}

impl AutoLists {
    /// Takes in whether the song is marked instrumental; returns whether that is news.
    fn mark(&mut self, path: String, is: bool) -> bool {
        if is == self.instrumental.contains(&path) {
            return false;
        }
        let songs = Arc::make_mut(&mut self.instrumental);
        if is {
            songs.insert(path)
        } else {
            songs.remove(&path)
        }
    }

    /// 2.59.1: what the computer whose library is in use tells of its songs' marks.
    pub(crate) fn take_connected(&mut self, marks: &Marks) {
        let Marks::Songs(songs) = marks else { return };
        let mut all: HashSet<String> = self.instrumental.iter().filter(|p| !is_network_path(p)).cloned().collect();
        all.extend(songs.iter().cloned());
        if all != *self.instrumental {
            self.instrumental = Arc::new(all);
            self.gen += 1;
        }
    }

    /// 2.59.1: the other computer's lyrics of its song at the address `path` are the mark, or are not.
    /// Returns whether that is news.
    pub(crate) fn connected_mark(&mut self, path: &str, is: bool) -> bool {
        let news = self.mark(path.to_string(), is);
        self.gen += u64::from(news);
        news
    }

    /// 2.59.1: another library is opened: nothing is known of its songs.
    pub(crate) fn forget_connected(&mut self) {
        self.take_connected(&Marks::Songs(vec![]));
    }
}

impl Player {
    /// Whether the song is an audiobook by its genre or file type (`rail::is_audiobook()`).
    pub fn natural_audiobook(&self, t: &Track) -> bool {
        realhires::rail::is_audiobook(&t.path, &musiclib::split_genres(&t.genre, &self.lib.known_genres))
    }

    /// Whether the song is an audiobook: the user's choice, else its genre or file type.
    pub fn is_audiobook(&self, t: &Track) -> bool {
        match self.state.audiobooks.get(&t.path) {
            Some(v) => *v,
            None => self.natural_audiobook(t),
        }
    }

    /// The library's songs without the audiobooks (All Songs, Play of the whole library).
    pub fn music_songs(&self) -> Vec<&Track> {
        self.lib.tracks.iter().filter(|t| !self.is_audiobook(t)).collect()
    }

    /// The audiobooks, as the Audiobooks page lists them (sorted as song lists are).
    pub fn audiobook_songs(&self) -> Vec<String> {
        let books: Vec<&Track> = self.lib.tracks.iter().filter(|t| self.is_audiobook(t)).collect();
        self.sorted_songs(books).iter().map(|t| t.path.clone()).collect()
    }

    /// The songs marked instrumental that are in the library, sorted as song lists are.
    pub fn instrumental_songs(&self) -> Vec<String> {
        let songs: Vec<&Track> = self.lib.tracks.iter().filter(|t| self.autolists.instrumental.contains(&t.path)).collect();
        self.sorted_songs(songs).iter().map(|t| t.path.clone()).collect()
    }

    /// The library without its audiobooks, worked out once per library and change of the
    /// audiobooks; None when it has none (then the library itself).  The For You mixes and
    /// the Moods pages are made from it.
    pub fn music_tracks(&mut self) -> Option<Arc<Vec<Track>>> {
        let key = (self.lib.gen, self.autolists.gen);
        if let Some((k, v)) = &self.autolists.music {
            if *k == key {
                return v.clone();
            }
        }
        let v = if self.lib.tracks.iter().any(|t| self.is_audiobook(t)) {
            Some(Arc::new(self.lib.tracks.iter().filter(|t| !self.is_audiobook(t)).cloned().collect()))
        } else {
            None
        };
        self.autolists.music = Some((key, v.clone()));
        v
    }

    /// What the For You mixes and the month's playlist are made from: `music_tracks()`, and
    /// (issue #13 item 35) without the songs marked instrumental while Leave out instrumental
    /// songs is on.
    pub fn mix_tracks(&mut self) -> Option<Arc<Vec<Track>>> {
        if self.autolists.left_out.is_empty() {
            return self.music_tracks();
        }
        let key = (self.lib.gen, self.autolists.gen);
        if let Some((k, v)) = &self.autolists.mixable {
            if *k == key {
                return Some(v.clone());
            }
        }
        let music = self.music_tracks();
        let all = music.as_deref().map(Vec::as_slice).unwrap_or(&self.lib.tracks);
        let v: Arc<Vec<Track>> = Arc::new(all.iter().filter(|t| !self.autolists.left_out.contains(&t.path)).cloned().collect());
        self.autolists.mixable = Some((key, v.clone()));
        Some(v)
    }

    /// The songs the queue passes over now (`PlayQueue::set_left_out()`).
    pub(crate) fn songs_left_out(&self) -> Arc<HashSet<String>> {
        self.autolists.left_out.clone()
    }

    /// The marks of the songs marked instrumental, read once wanted (`AutoLists`): the
    /// thread's answers, the songs whose lyrics changed, and the songs added to the library.
    pub fn autolists_tick(&mut self) {
        let leave_out = self.scanner.cfg.leave_out_instrumental; // issue #13 item 35
        // 2.59.1: ... and once a device wants the library, which has them told
        self.autolists.wanted |= leave_out || self.remote.hub.as_ref().is_some_and(|h| h.library_asked());
        let touched = std::mem::take(&mut self.scanner.lyrics_touched);
        let mut changed = false;
        for path in touched {
            if is_network_path(&path) || (!self.autolists.checked.contains(&path) && !self.autolists.wanted) {
                continue; // read with the rest once the page is wanted
            }
            let now = marked(&path);
            self.autolists.checked.insert(path.clone());
            changed |= self.autolists.mark(path, now);
        }
        if let Some(rx) = &self.autolists.rx {
            match rx.try_recv() {
                Ok(found) => {
                    for (path, is) in found {
                        self.autolists.checked.insert(path.clone());
                        changed |= is && self.autolists.mark(path, true);
                    }
                    self.autolists.rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.autolists.rx = None,
            }
        }
        if self.autolists.wanted && self.autolists.rx.is_none() && self.autolists.seen != Some(self.lib.gen) && !self.reading_library() {
            self.autolists.seen = Some(self.lib.gen);
            let unread = |t: &&Track| !is_network_path(&t.path) && !self.autolists.checked.contains(&t.path);
            let todo: Vec<String> = self.lib.tracks.iter().filter(unread).map(|t| t.path.clone()).collect();
            if !todo.is_empty() {
                let (tx, rx) = mpsc::channel();
                let ctx = self.ctx.clone();
                let _ = std::thread::Builder::new().name("instrumental-marks".into()).spawn(move || {
                    let found: Vec<(String, bool)> = todo.into_iter().map(|p| (p.clone(), marked(&p))).collect();
                    let _ = tx.send(found);
                    ctx.request_repaint();
                });
                self.autolists.rx = Some(rx);
            }
        }
        if changed {
            self.autolists.gen += 1;
        }
        if self.autolists.left_out_for != Some((leave_out, self.autolists.gen)) {
            let songs = if leave_out { self.autolists.instrumental.clone() } else { Arc::default() };
            if *songs != *self.autolists.left_out {
                self.autolists.left_out = songs.clone();
                self.autolists.gen += 1; // (the mixes are made again)
                if let Some(q) = self.queue.as_mut() {
                    q.set_left_out(songs);
                    self.update_next();
                }
            }
            self.autolists.left_out_for = Some((leave_out, self.autolists.gen));
        }
    }

    /// Whether the marks are still being read (the Instrumental page says so).
    pub fn instrumental_reading(&self) -> bool {
        self.connlib.connected.as_ref().is_some_and(|c| c.marks == Told::Reading) || self.own_marks_reading()
    }

    fn own_marks_reading(&self) -> bool {
        self.autolists.rx.is_some() || (self.autolists.wanted && self.autolists.seen != Some(self.lib.gen))
    }

    /// 2.59.1: the songs of this library marked instrumental, for the devices that use it (None:
    /// they are not read, or not all of them).
    pub(crate) fn instrumental_told(&self) -> Option<Arc<HashSet<String>>> {
        (self.autolists.wanted && !self.own_marks_reading()).then(|| self.autolists.instrumental.clone())
    }

    /// The number of songs marked instrumental, for the Library page (starts reading them).
    pub fn instrumental_count(&mut self) -> usize {
        self.autolists.wanted = true;
        self.lib.tracks.iter().filter(|t| self.autolists.instrumental.contains(&t.path)).count()
    }

    /// The number of audiobooks, for the Library page.
    /// (from `music_tracks()`, worked out once per library and change of the audiobooks: the
    /// phone's Library page counted them in every frame, 3 ms each for 5,000 songs, issue #96)
    pub fn audiobook_count(&mut self) -> usize {
        self.music_tracks().map_or(0, |m| self.lib.tracks.len().saturating_sub(m.len()))
    }

    /// Add to Audiobooks / Remove from Audiobooks for `paths` (one song or several): Remove
    /// when every one is an audiobook already, else Add.
    pub fn audiobook_item(&mut self, ui: &mut Ui, paths: &[String]) {
        let tracks: Vec<&Track> = paths.iter().filter_map(|p| self.lib.track(p)).collect();
        if tracks.is_empty() {
            return;
        }
        let all = tracks.iter().all(|t| self.is_audiobook(t));
        let text = if all { tr!("Remove from Audiobooks") } else { tr!("Add to Audiobooks") };
        if ui.button(text).clicked() {
            self.set_audiobooks(paths, !all);
            ui.close();
        }
    }

    /// Make `paths` audiobooks or not (saved in player.json).
    pub fn set_audiobooks(&mut self, paths: &[String], on: bool) {
        if self.audiobooks_elsewhere() {
            return; // 2.59: they are that computer's, which is too old
        }
        let mut changed = false;
        for p in paths {
            let Some(natural) = self.lib.track(p).map(|t| self.natural_audiobook(t)) else { continue };
            changed |= self.state.set_audiobook(p, on, natural);
        }
        if changed {
            self.autolists.gen += 1;
            self.save_state();
        }
    }

    /// 2.30 (issue #13 1bm): the albums holding audiobooks (in the library's album order),
    /// worked out once per change of the library or of the audiobooks.
    pub fn audiobook_albums(&mut self) -> Vec<usize> {
        let key = (self.lib.gen, self.autolists.gen);
        if let Some((k, v)) = &self.autolists.book_albums {
            if *k == key {
                return v.clone();
            }
        }
        let books: HashSet<String> = self.audiobook_songs().into_iter().collect();
        let v: Vec<usize> =
            (0..self.lib.albums.len()).filter(|&i| self.lib.albums[i].tracks.iter().any(|t| books.contains(&t.path))).collect();
        self.autolists.book_albums = Some((key, v.clone()));
        v
    }

    /// 2.30 (issue #13 1bm, the user's ask: "audio books should not be displayed as list, be
    /// displayed like other songs/albums"): the Audiobooks page shows the audiobooks' albums
    /// as the Albums page does, as covers that open their album, under Play and Shuffle of
    /// every audiobook; the page's search box keeps the albums whose name or artist matches.
    fn audiobooks_page(&mut self, ui: &mut Ui, pal: &Palette) {
        let all = self.audiobook_albums();
        let list = self.filter_albums("audiobooks", &all);
        let count = self.page_filtering().then(|| of_count(list.len(), all.len(), "album"));
        self.search_title(ui, pal, i18n::tr("Audiobooks"), count);
        if all.is_empty() {
            let hint = tr!("Audiobooks appear here: songs whose genre is Audiobook or Spoken Word, .m4b files, and songs you add with Add to Audiobooks in a song's menu. They stay out of All Songs, the For You mixes, Moods and shuffling the whole library.");
            ui.label(RichText::new(hint).color(pal.secondary));
            return;
        }
        if list.is_empty() {
            self.nothing_matches(ui, pal);
            return;
        }
        ui.horizontal(|ui| {
            if pill(ui, pal, Icon::Play, tr!("Play")).clicked() {
                let songs = self.audiobook_songs();
                self.play_in_order(songs, "Audiobooks");
            }
            if pill(ui, pal, Icon::Shuffle, tr!("Shuffle")).clicked() {
                let songs = self.audiobook_songs();
                self.shuffle_list(songs, "Audiobooks");
            }
        });
        ui.add_space(10.0);
        self.album_grid(ui, pal, &list);
    }

    /// The Audiobooks page and the Instrumental playlist: Play, Shuffle and the songs, or a
    /// line on how songs get there.
    pub fn autolist_page(&mut self, ui: &mut Ui, pal: &Palette, books: bool) {
        if books {
            self.audiobooks_page(ui, pal);
            return;
        }
        // the English name is the queue's (and the table's id); shown translated
        let (id, title) = if books { ("audiobooks", "Audiobooks") } else { ("instrumental", "Instrumental") };
        if !books {
            self.autolists.wanted = true;
        }
        let sort = Some(self.song_sort);
        let all = self.cached_list(id, sort, |p| if books { p.audiobook_songs() } else { p.instrumental_songs() });
        let list = self.filter_songs(id, all.clone()); // 2.6 (1ac): the page's search box
        let count = self.page_filtering().then(|| of_count(list.len(), all.len(), "song"));
        self.search_title(ui, pal, i18n::tr(title), count);
        if list.is_empty() && !all.is_empty() {
            self.nothing_matches(ui, pal);
            return;
        }
        if list.is_empty() {
            let hint = if self.instrumental_reading() {
                tr!("Looking for the songs marked instrumental…").to_string()
            } else if let Some(c) = self.connlib.connected.as_ref().filter(|c| c.marks == Told::No) {
                tr!(
                    "The songs of {name} marked instrumental are shown here once it has version {version} or newer.",
                    name = short_name(&c.name),
                    version = crate::connlib::MARKS_SINCE
                )
            } else {
                tr!("Songs marked instrumental appear here. Mark a song with Mark as Instrumental in its menu, or several chosen songs at once.").to_string()
            };
            ui.label(RichText::new(hint).color(pal.secondary));
            return;
        }
        ui.horizontal(|ui| {
            if pill(ui, pal, Icon::Play, tr!("Play")).clicked() {
                self.play_in_order(list.to_vec(), title);
            }
            if pill(ui, pal, Icon::Shuffle, tr!("Shuffle")).clicked() {
                self.shuffle_list(list.to_vec(), title);
            }
        });
        ui.add_space(10.0);
        self.song_table(ui, pal, &list, title, true);
    }
}
