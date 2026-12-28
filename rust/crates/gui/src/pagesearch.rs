//! 2.6 (1ac): a search box on every page that lists things.  It sits at the top right of
//! the page's header and narrows only that page as the user types: a song list keeps the
//! songs whose title, artist, album, album artist, genre or composer hold the words typed,
//! a page of cards (albums, artists, genres, playlists, mixes, moods) the cards whose name
//! (and, for albums, artist) do, Folders its subfolders by name and its songs as a song
//! list, Most Played its rows.  The matching is `realhires::textmatch` (case, accents and
//! punctuation ignored, parts of words count).  While a filter is on the header says "12 of
//! 340 songs"; Esc or the box's × clears it; Ctrl/Cmd+F puts the keyboard in it; each page
//! keeps its own text until the app is closed; Play and Shuffle play the songs shown.
//!
//! Built in the Rust app only (the Python app is being retired).  What a box keeps is
//! worked out once per list, library, language and text (`filter_songs()`,
//! `filter_items()`), never per frame, and the songs' folded fields once per library.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::{pos2, vec2, Align, CornerRadius, Key, Layout, Margin, Modifiers, Rect, RichText, Sense, Ui};
use realhires::i18n;
use realhires::textmatch::{self, Query};
use realhires::{n_, tr};

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{LibView, Page, Player};

/// The box's width: room for a few words, and the header's buttons keep theirs at 1024 px.
pub const BOX_W: f32 = 200.0;
/// At most this many lists are remembered (the lists of pages seen recently).
const MEMO_MAX: usize = 64;

/// Whether a page has a search box: every page that lists things (not the Library start
/// page, Now Playing, Settings, Your Stats and its places, the Quality check, Search).
pub fn has_box(page: &Page) -> bool {
    matches!(
        page,
        Page::AllSongs
            | Page::Folders(_)
            | Page::Albums
            | Page::Album(_)
            | Page::Artists
            | Page::AlbumArtists
            | Page::Genres
            | Page::Years
            | Page::Composers
            | Page::Group(..)
            | Page::Playlists
            | Page::Playlist(_)
            | Page::Liked
            | Page::Disliked
            | Page::Audiobooks
            | Page::Instrumental
            | Page::RecentlyPlayed
            | Page::Recent
            | Page::MostPlayed
            | Page::GenrePlays(_)
            | Page::Tab(_)
            | Page::Moods
            | Page::Mood(..)
            | Page::ForYou
            | Page::Mix(_)
    ) || matches!(page, Page::Network(key) if key.starts_with(crate::netpage::NET_PREFIX)) // 2.13 (item 10): a folder of another computer
}

/// "12 of 340 songs", "3 of 40 albums"…: what a page's header says while its box narrows it.
pub fn of_count(n: usize, total: usize, noun: &str) -> String {
    let (one, many) = match noun {
        "song" => (n_!("{n} of 1 song"), n_!("{n} of {total} songs")),
        "album" => (n_!("{n} of 1 album"), n_!("{n} of {total} albums")),
        "artist" => (n_!("{n} of 1 artist"), n_!("{n} of {total} artists")),
        "album artist" => (n_!("{n} of 1 album artist"), n_!("{n} of {total} album artists")),
        "genre" => (n_!("{n} of 1 genre"), n_!("{n} of {total} genres")),
        "year" => (n_!("{n} of 1 year"), n_!("{n} of {total} years")),
        "composer" => (n_!("{n} of 1 composer"), n_!("{n} of {total} composers")),
        "folder" => (n_!("{n} of 1 folder"), n_!("{n} of {total} folders")),
        "playlist" => (n_!("{n} of 1 playlist"), n_!("{n} of {total} playlists")),
        "mix" => (n_!("{n} of 1 mix"), n_!("{n} of {total} mixes")),
        "card" => (n_!("{n} of 1 card"), n_!("{n} of {total} cards")),
        _ => (n_!("{n} of {total}"), n_!("{n} of {total}")),
    };
    let template = i18n::tr(if total == 1 { one } else { many });
    let num = |v: usize| realhires::stats::thousands(v as i64);
    i18n::fill(template, &[("n", num(n)), ("total", num(total))])
}

/// A song's fields folded for matching: title, artist, album, album artist, genre and
/// composer, "Unknown Artist" and "Unknown Album" also as shown (a song the library no
/// longer has: its file name).
fn song_text(lib: &LibView, path: &str) -> String {
    match lib.track(path) {
        Some(t) => {
            let (artist, album) = (t.display_artist(), t.display_album());
            textmatch::fold_fields(&[
                &t.display_title(),
                &artist,
                i18n::tr_name(&artist),
                &album,
                i18n::tr_name(&album),
                &t.album_artist,
                &t.genre_field(),
                &t.composer,
            ])
        }
        None => textmatch::fold(&realhires::paths::stem(path)),
    }
}

/// What a song list's box kept, for these words, library and list.
struct SongsMemo {
    words: Vec<String>,
    gen: u64,
    lang: &'static str,
    input: Arc<Vec<String>>,
    output: Arc<Vec<String>>,
}

/// What a page of cards' (or rows') box kept: the indices of the items kept.
struct ItemsMemo {
    words: Vec<String>,
    gen: u64,
    lang: &'static str,
    input: Box<dyn Any>,
    output: Arc<Vec<usize>>,
}

/// The boxes' state (`Player::page_search`).
#[derive(Default)]
pub struct PageSearch {
    /// the text of each page's box, kept until the app is closed
    pub texts: HashMap<Page, String>,
    /// Ctrl/Cmd+F: the page's box takes the keyboard in this frame
    pub(crate) focus: bool,
    /// the folded fields of each song (`song_text()`) of the library and language `hay_gen`
    hay_gen: (u64, &'static str),
    hay: HashMap<String, String>,
    songs: HashMap<String, SongsMemo>,
    items: HashMap<String, ItemsMemo>,
    /// a pop-up menu was open when the frame began (Esc closes it, not the filter)
    pub popup_open: bool,
    /// where the box and its × were drawn in the last frame (tests)
    pub box_rect: Option<Rect>,
    pub clear_rect: Option<Rect>,
    /// how many times a box's list was worked out (tests: never per frame)
    pub computed: usize,
}

impl PageSearch {
    /// The page has been drawn: a Ctrl/Cmd+F that found no box (an empty page) is dropped,
    /// so that it does not take the keyboard to the box of a page shown later.
    pub fn frame_end(&mut self) {
        self.focus = false;
    }

    /// The folded fields of a song, worked out once per library.
    fn hay<'a>(&'a mut self, lib: &LibView, path: &str) -> &'a str {
        let key = (lib.gen, i18n::language());
        if self.hay_gen != key {
            self.hay.clear();
            self.hay_gen = key;
        }
        if !self.hay.contains_key(path) {
            self.hay.insert(path.to_string(), song_text(lib, path));
        }
        &self.hay[path]
    }
}

impl Player {
    /// The text in the box of the page shown ("" for a page without one).
    pub fn page_text(&self) -> &str {
        if !has_box(&self.page) {
            return "";
        }
        self.page_search.texts.get(&self.page).map(String::as_str).unwrap_or("")
    }

    /// The words the page shown is narrowed to (none: the page shows everything).
    pub fn page_query(&self) -> Query {
        Query::new(self.page_text())
    }

    /// Whether the page shown is narrowed by its box.
    pub fn page_filtering(&self) -> bool {
        !self.page_query().is_empty()
    }

    /// Put `text` into the box of the page shown.
    pub fn set_page_text(&mut self, text: &str) {
        if text.is_empty() {
            self.page_search.texts.remove(&self.page);
        } else {
            self.page_search.texts.insert(self.page.clone(), text.to_string());
        }
    }

    /// Ctrl/Cmd+F: the keyboard goes to the box of the page shown (false: it has none).
    pub fn focus_page_search(&mut self) -> bool {
        if has_box(&self.page) {
            self.page_search.focus = true;
        }
        has_box(&self.page)
    }

    /// The songs of `list` that the page's box keeps, in their order (`list` itself while it
    /// narrows nothing).  `id` names the list (one per page); the result is worked out again
    /// only when the list, the library or the words change.
    pub fn filter_songs(&mut self, id: &str, list: Arc<Vec<String>>) -> Arc<Vec<String>> {
        let q = self.page_query();
        if q.is_empty() {
            return list;
        }
        let gen = self.lib.gen;
        let lang = i18n::language();
        if let Some(m) = self.page_search.songs.get(id) {
            if m.gen == gen
                && m.lang == lang
                && m.words == q.words()
                && (Arc::ptr_eq(&m.input, &list) || m.input == list)
            {
                return m.output.clone();
            }
        }
        let lib = &self.lib;
        let s = &mut self.page_search;
        let out: Vec<String> = list.iter().filter(|p| q.matches_folded(s.hay(lib, p))).cloned().collect();
        let out = Arc::new(out);
        s.computed += 1;
        if s.songs.len() > MEMO_MAX {
            s.songs.clear();
        }
        s.songs.insert(
            id.to_string(),
            SongsMemo { words: q.words().to_vec(), gen, lang, input: list, output: out.clone() },
        );
        out
    }

    /// The items (cards, rows) of a page that its box keeps, as indices into `keys`, or None
    /// while it narrows nothing.  `names` gives an item's names (an album's title and
    /// artist, a genre's name…), asked only when the items, the library, the language or
    /// the words changed.
    pub fn filter_items<K: PartialEq + Clone + 'static>(
        &mut self,
        id: &str,
        keys: &[K],
        names: impl Fn(&Player, &K) -> Vec<String>,
    ) -> Option<Arc<Vec<usize>>> {
        let q = self.page_query();
        if q.is_empty() {
            return None;
        }
        let gen = self.lib.gen;
        let lang = i18n::language();
        if let Some(m) = self.page_search.items.get(id) {
            let same = m.input.downcast_ref::<Vec<K>>().is_some_and(|v| v.as_slice() == keys);
            if m.gen == gen && m.lang == lang && m.words == q.words() && same {
                return Some(m.output.clone());
            }
        }
        let out: Vec<usize> = keys
            .iter()
            .enumerate()
            .filter(|(_, k)| {
                let n = names(self, k);
                let refs: Vec<&str> = n.iter().map(String::as_str).collect();
                q.matches(&refs)
            })
            .map(|(i, _)| i)
            .collect();
        let out = Arc::new(out);
        let s = &mut self.page_search;
        s.computed += 1;
        if s.items.len() > MEMO_MAX {
            s.items.clear();
        }
        s.items.insert(
            id.to_string(),
            ItemsMemo { words: q.words().to_vec(), gen, lang, input: Box::new(keys.to_vec()), output: out.clone() },
        );
        Some(out)
    }

    /// The album cards (indices into the library's albums) the box keeps: by title and artist.
    pub fn filter_albums(&mut self, id: &str, albums: &[usize]) -> Vec<usize> {
        match self.filter_items(id, albums, |p, a| album_names(p, *a)) {
            Some(kept) => kept.iter().map(|i| albums[*i]).collect(),
            None => albums.to_vec(),
        }
    }

    /// The cards of a grouping page (indices into `lib.groups(kind)`) the box keeps, by name.
    pub fn filter_groups(&mut self, kind: &'static str) -> Vec<usize> {
        // 2.10: the pinned ones first; 2.35: Artists in the order chosen
        let all = self.groups_in_order(kind).to_vec();
        match self.filter_items(&format!("groups:{kind}"), &all, |p, i| group_names(p, kind, *i)) {
            Some(kept) => kept.iter().map(|i| all[*i]).collect(),
            None => all,
        }
    }

    /// The songs the page shown plays (Play of the playback bar with nothing playing): the
    /// songs its box keeps.  Song lists keep their matching songs; on pages of album cards
    /// the songs of the albums shown, on the grouping pages those of the cards shown, on
    /// Playlists those of the playlists shown.  Worked out now (a click, not every frame).
    pub fn page_songs_shown(&self, list: Vec<String>) -> Vec<String> {
        let q = self.page_query();
        if q.is_empty() {
            return list;
        }
        match &self.page {
            // cards of labels: Play plays the library (the cards are not songs)
            Page::Moods | Page::ForYou => list,
            Page::Albums | Page::Recent | Page::Group("artists" | "album_artists", _) => {
                let keep: HashSet<usize> =
                    (0..self.lib.albums.len()).filter(|a| matches_names(&q, &album_names(self, *a))).collect();
                list.into_iter()
                    .filter(|p| {
                        self.lib
                            .track(p)
                            .and_then(|t| self.lib.album_index.get(&t.song().album_key()))
                            .is_some_and(|a| keep.contains(a))
                    })
                    .collect()
            }
            Page::Artists | Page::AlbumArtists | Page::Genres | Page::Years | Page::Composers => {
                let kind = grouping_kind(&self.page);
                let keep: HashSet<&str> = (0..self.lib.groups(kind).len())
                    .filter(|i| matches_names(&q, &group_names(self, kind, *i)))
                    .flat_map(|i| self.lib.groups(kind)[i].tracks.iter().map(|t| t.path.as_str()))
                    .collect();
                list.into_iter().filter(|p| keep.contains(p.as_str())).collect()
            }
            Page::Playlists => {
                let keep: HashSet<&str> = self
                    .state
                    .playlists
                    .iter()
                    .filter(|pl| q.matches(&[&pl.name]))
                    .flat_map(|pl| pl.songs.iter().map(String::as_str))
                    .collect();
                list.into_iter().filter(|p| keep.contains(p.as_str())).collect()
            }
            _ => list.into_iter().filter(|p| q.matches_folded(&song_text(&self.lib, p))).collect(),
        }
    }

    // ------------------------------------------------------------------ the box ---

    /// The box of the page shown, `BOX_W` wide, where the caller's layout puts it: a
    /// magnifier, the text (a hint while empty) and, with text, × to clear it.
    pub fn page_search_box(&mut self, ui: &mut Ui, pal: &Palette) {
        self.page_search_box_of(ui, pal, BOX_W);
    }

    /// The same, `width` wide (2.61: narrower where the buttons beside it leave less room).
    pub fn page_search_box_of(&mut self, ui: &mut Ui, pal: &Palette, width: f32) {
        let page = self.page.clone();
        let id = egui::Id::unique(("page-search", &page));
        let mut text = self.page_search.texts.get(&page).cloned().unwrap_or_default();
        // Esc while typing in the box empties it (egui took the keyboard away from it when
        // the frame began); the key is used up, so it closes no window as well
        let esc = ui.input(|i| i.key_pressed(Key::Escape));
        if esc && !self.page_search.popup_open && ui.memory(|m| m.had_focus_last_frame(id)) {
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            text.clear();
        }
        if std::mem::take(&mut self.page_search.focus) {
            ui.memory_mut(|m| m.request_focus(id));
            // what is there already is chosen, so typing replaces it
            let mut st = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            let end = egui::text::CCursor::new(text.chars().count());
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
            st.store(ui.ctx(), id);
        }
        let edit = egui::TextEdit::singleline(&mut text)
            .id(id)
            .hint_text(tr!("Filter"))
            .desired_width(width)
            .margin(Margin { left: 26, right: 24, top: 5, bottom: 5 });
        let resp = ui.add(edit);
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            // Enter ends the typing; it does not play the song chosen in the list below as well
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        }
        let r = resp.rect;
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(14.0, 14.0)),
            Icon::Search,
            pal.secondary,
        );
        let mut clear_rect = None;
        if !text.is_empty() {
            let x = Rect::from_center_size(pos2(r.right() - 13.0, r.center().y), vec2(18.0, 18.0));
            // (on a phone a finger's size, APK 1.2)
            let hit = if crate::phone::is_phone(ui.ctx()) { x.expand(8.0) } else { x };
            let xr = ui.interact(hit, id.with("clear"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if xr.hovered() {
                ui.painter().rect_filled(x, CornerRadius::same(9), pal.hover);
            }
            icons::paint(ui.painter(), x.shrink(4.0), Icon::Close, pal.secondary);
            let xr = xr.on_hover_text(tr!("Clear the filter"));
            if xr.clicked() {
                text.clear();
            }
            clear_rect = Some(x);
        }
        self.page_search.box_rect = Some(r);
        self.page_search.clear_rect = clear_rect;
        if text.is_empty() {
            self.page_search.texts.remove(&page);
        } else {
            self.page_search.texts.insert(page, text);
        }
    }

    /// A page's header row: `left` (a back link, the path of a folder…) in the width the box
    /// leaves, and the box at the right.
    pub fn search_row(&mut self, ui: &mut Ui, pal: &Palette, left: impl FnOnce(&mut Player, &mut Ui)) {
        ui.horizontal(|ui| {
            let room = (ui.available_width() - BOX_W - 16.0).max(80.0);
            ui.vertical(|ui| {
                ui.set_max_width(room);
                left(self, ui);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.page_search_box(ui, pal));
        });
    }

    /// A page's title with the box at the right and, while the box narrows the page,
    /// `count` ("12 of 340 songs") under the title.
    pub fn search_title(&mut self, ui: &mut Ui, pal: &Palette, title: &str, count: Option<String>) {
        self.search_row(ui, pal, |_, ui| {
            // 2.6 (1ag): cut with "…" (whole on hover) before the box, never under it
            ui.add(egui::Label::new(RichText::new(title).font(look::title(28.0)).color(pal.text)).truncate());
        });
        if let Some(c) = count {
            ui.label(RichText::new(c).color(pal.secondary));
        }
        ui.add_space(12.0);
    }

    /// What a page whose box kept nothing says instead of its list.
    pub fn nothing_matches(&self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(8.0);
        ui.label(
            RichText::new(tr!("Nothing on this page matches “{text}”.", text = self.page_text().trim()))
                .color(pal.secondary),
        );
    }

    /// Esc with no window, dialog or menu open and the keyboard elsewhere: the box of the
    /// page shown is emptied (true: it had text).
    pub fn esc_clears_page_search(&mut self) -> bool {
        if self.page_search.popup_open || self.scanner.has_window() || self.page_text().is_empty() {
            return false;
        }
        self.set_page_text("");
        true
    }
}

/// At most this many artists, albums and genres in a row of the Search page (2.6, 2), and
/// songs in its list.
const SEARCH_ROW_MAX: usize = 60;
const SEARCH_SONGS_MAX: usize = 2000;

/// What the Search page found (2.6, 2): the artists, albums and genres (indices into
/// `lib.artists`, `lib.albums`, `lib.genres`) whose names hold every word typed, and the
/// songs whose title, artist, album, album artist, genre or composer do.
#[derive(Default)]
pub struct SearchHits {
    pub artists: Vec<usize>,
    pub albums: Vec<usize>,
    pub genres: Vec<usize>,
    /// 2.6.1 (1ba): the composers row, after the genres
    pub composers: Vec<usize>,
    pub songs: Vec<String>,
}

/// The Search page's results (`Player::search_memo`): worked out once per words, library
/// and language, never per frame.
#[derive(Default)]
pub struct SearchMemo {
    key: Option<(Vec<String>, u64, usize, &'static str)>,
    hits: Arc<SearchHits>,
    /// how many times the results were worked out (tests: never per frame)
    pub computed: usize,
    /// where the Artists and Genres links were drawn in the last frame: (grouping, name, rect)
    pub links: Vec<(&'static str, String, Rect)>,
}

impl Player {
    /// The Search page's results for `search_query` (nothing for words of only punctuation).
    pub fn search_hits(&mut self) -> Arc<SearchHits> {
        let q = Query::new(&self.search_query);
        let key = (q.words().to_vec(), self.lib.gen, self.lib.tracks.len(), i18n::language());
        if self.search_memo.key.as_ref() != Some(&key) {
            let hits = if q.is_empty() {
                SearchHits::default()
            } else {
                let p = &*self;
                // 2.6 (2b): the closest match first (the name as typed, then names starting with
                // it, then holding it as words, then the rest; more songs first within each)
                let groups = |kind: &'static str| -> Vec<usize> {
                    let mut v: Vec<usize> =
                        (0..p.lib.groups(kind).len()).filter(|i| matches_names(&q, &group_names(p, kind, *i))).collect();
                    textmatch::closest_first(&q, &mut v, |i| (group_names(p, kind, *i), p.lib.groups(kind)[*i].tracks.len()));
                    v.truncate(SEARCH_ROW_MAX);
                    v
                };
                let mut albums: Vec<usize> = (0..p.lib.albums.len()).filter(|a| matches_names(&q, &album_names(p, *a))).collect();
                textmatch::closest_first(&q, &mut albums, |a| (album_names(p, *a), p.lib.albums[*a].tracks.len()));
                albums.truncate(SEARCH_ROW_MAX);
                SearchHits {
                    artists: groups("artists"),
                    albums,
                    genres: groups("genres"),
                    composers: groups("composers"),
                    songs: p
                        .lib
                        .tracks
                        .iter()
                        .filter(|t| q.matches_folded(&song_text(&p.lib, &t.path)))
                        .take(SEARCH_SONGS_MAX)
                        .map(|t| t.path.clone())
                        .collect(),
                }
            };
            self.search_memo.key = Some(key);
            self.search_memo.hits = Arc::new(hits);
            self.search_memo.computed += 1;
        }
        self.search_memo.hits.clone()
    }
}

/// The names an album card is found by: its title and artist (also as shown, translated).
fn album_names(p: &Player, a: usize) -> Vec<String> {
    let al = &p.lib.albums[a];
    let mut v = vec![al.title.clone(), al.artist.clone()];
    for n in [i18n::tr_name(&al.title), i18n::tr_name(&al.artist)] {
        if !v.iter().any(|x| x.as_str() == n) {
            v.push(n.to_string());
        }
    }
    v
}

/// The names a grouping's card is found by: its name (also as shown, "Unknown Year"
/// translated), and for the folder of the songs without a composer (genre) its label too,
/// "Songs without a composer" in the language in use (2.6, 1t).
fn group_names(p: &Player, kind: &str, i: usize) -> Vec<String> {
    let name = p.lib.groups(kind)[i].name.clone();
    let mut names = vec![name.clone()];
    for shown in [i18n::tr_name(&name).to_string(), crate::player::group_label(kind, &name)] {
        if !names.contains(&shown) {
            names.push(shown);
        }
    }
    names
}

fn matches_names(q: &Query, names: &[String]) -> bool {
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    q.matches(&refs)
}

/// The grouping a grouping page shows ("artists", "genres"…).
fn grouping_kind(page: &Page) -> &'static str {
    match page {
        Page::AlbumArtists => "album_artists",
        Page::Genres => "genres",
        Page::Years => "years",
        Page::Composers => "composers",
        _ => "artists",
    }
}

#[cfg(test)]
mod tests {
    //! The search box of every page in the egui player, headlessly in a 1024 x 768 window
    //! (the CI runners' screens): it narrows All Songs, the Albums page's cards, the Genres
    //! page's cards, a genre's songs and an artist's albums as the user types, the header
    //! says "N of M", Esc (typing or not) and × clear it, Ctrl/Cmd+F puts the keyboard in
    //! it, each page keeps its own text, Play and Shuffle play only the songs shown, what a
    //! box keeps is not worked out again in every frame, and all of it in Japanese.
    use super::*;
    use egui::{Event, Modifiers, Pos2};
    use realhires::settings::Settings;
    use realhires::{musiclib, playerstate};
    use std::process::Command;
    use std::time::{Duration, Instant};

    const W: f32 = 1024.0;
    const H: f32 = 768.0;

    fn song(dir: &std::path::Path, artist: &str, album: &str, genre: &str, title: &str, n: u32) -> String {
        // "AC/DC" cannot be a folder's name
        let d = dir.join(artist.replace('/', "-")).join(album);
        std::fs::create_dir_all(&d).unwrap();
        let out = d.join(format!("{n:02} {title}.flac")).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=8000:duration=1", 300 + 40 * n);
        let meta = [
            format!("title={title}"),
            format!("artist={artist}"),
            format!("album={album}"),
            format!("track={n}"),
            format!("genre={genre}"),
        ];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        realhires::paths::abspath(&out)
    }

    /// One frame of the 1024 x 768 window with these events and modifiers held: every text
    /// drawn and where.
    fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>, modifiers: Modifiers) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        // the modifiers held during the frame (egui takes them from this event)
        let events = std::iter::once(Event::ModifiersChanged(modifiers)).chain(events).collect();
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

    /// A few frames, then the texts of the page (not the sidebar's or the playback bar's).
    fn page(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
        for _ in 0..3 {
            run(ctx, p, vec![], Modifiers::NONE);
        }
        let all = run(ctx, p, vec![], Modifiers::NONE);
        let side = p.layout_ui.sidebar_rect.expect("the sidebar");
        let (top, bottom) = if p.state.layout.bar_bottom() { (0.0, H - 70.0) } else { (70.0, H) };
        all.into_iter()
            .filter(|(_, r)| {
                (r.left() >= side.right() || r.right() <= side.left()) && r.top() >= top && r.bottom() <= bottom
            })
            .collect()
    }

    fn names(texts: &[(String, Rect)]) -> Vec<&str> {
        texts.iter().map(|(t, _)| t.as_str()).collect()
    }

    fn has(texts: &[(String, Rect)], s: &str) -> bool {
        texts.iter().any(|(t, _)| t == s)
    }

    fn at(texts: &[(String, Rect)], s: &str) -> Rect {
        texts.iter().find(|(t, _)| t == s).unwrap_or_else(|| panic!("no {s:?} in {:?}", names(texts))).1
    }

    fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        run(ctx, p, vec![Event::PointerMoved(at)], Modifiers::NONE);
        for pressed in [true, false] {
            let e = Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            run(ctx, p, vec![e], Modifiers::NONE);
        }
        run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))], Modifiers::NONE);
    }

    /// A key pressed with these modifiers held (let go in the next frame).
    fn key(ctx: &egui::Context, p: &mut Player, key: egui::Key, modifiers: Modifiers) {
        let e = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        run(ctx, p, vec![e], modifiers);
        run(ctx, p, vec![], Modifiers::NONE);
    }

    fn typed(ctx: &egui::Context, p: &mut Player, text: &str) {
        run(ctx, p, vec![Event::Text(text.to_string())], Modifiers::NONE);
    }

    /// Ctrl+F (Cmd+F on macOS).
    fn cmd_f(ctx: &egui::Context, p: &mut Player) {
        let mac = cfg!(target_os = "macos");
        key(ctx, p, egui::Key::F, Modifiers { command: true, ctrl: !mac, mac_cmd: mac, ..Modifiers::NONE });
    }

    fn box_focused(ctx: &egui::Context, p: &Player) -> bool {
        let id = egui::Id::unique(("page-search", &p.page));
        ctx.memory(|m| m.has_focus(id))
    }

    fn queued(p: &Player) -> Vec<String> {
        let mut v = p.queue.as_ref().map(|q| q.order.clone()).unwrap_or_default();
        v.sort();
        v
    }

    fn sorted(v: &[&String]) -> Vec<String> {
        let mut v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
        v.sort();
        v
    }

    #[test]
    fn page_search_26_narrows_each_page_counts_clears_and_plays_what_is_shown() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-page-search26-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
        let starboy = song(&music, "The Weeknd", "Starboy", "Soul", "Starboy", 1);
        let reminder = song(&music, "The Weeknd", "Starboy", "Soul", "Reminder", 2);
        let lights = song(&music, "The Weeknd", "After Hours", "Soul", "Blinding Lights", 1);
        let formation = song(&music, "Beyoncé", "Lemonade", "Pop", "Formation", 1);
        let hold = song(&music, "Beyoncé", "Lemonade", "Pop", "Hold Up", 2);
        let bells = song(&music, "AC/DC", "Back in Black", "Rock", "Hells Bells", 1);
        let thrill = song(&music, "AC/DC", "Back in Black", "Rock", "Shoot to Thrill", 2);
        let hatsukoi = song(&music, "宇多田ヒカル", "初恋", "J-Pop", "初恋", 1);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        let t0 = Instant::now();
        while !(p.lib.tracks.len() == 8 && !p.library_updating()) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
            run(&ctx, &mut p, vec![], Modifiers::NONE);
            std::thread::sleep(Duration::from_millis(20));
        }
        let titles = [
            "Starboy",
            "Reminder",
            "Blinding Lights",
            "Formation",
            "Hold Up",
            "Hells Bells",
            "Shoot to Thrill",
            "初恋",
        ];
        let shown =
            |t: &[(String, Rect)]| -> Vec<&'static str> { titles.iter().copied().filter(|s| has(t, s)).collect() };

        // ---- All Songs: the box at the top right of the header, empty, with its hint
        p.go(Page::AllSongs);
        let t = page(&ctx, &mut p);
        let b = p.page_search.box_rect.expect("the box");
        assert!(b.right() <= W - 20.0 && b.left() > W / 2.0 && b.top() < at(&t, "All Songs").bottom(), "{b:?}");
        assert!((b.width() - BOX_W).abs() < 1.0, "{b:?}");
        assert!(has(&t, "Filter") && p.page_search.clear_rect.is_none());
        assert_eq!(shown(&t).len(), 8, "{:?}", names(&t));
        assert!(!t.iter().any(|(s, _)| s.contains(" of ")), "no count while the box is empty");

        // ---- Ctrl/Cmd+F puts the keyboard in it; typing narrows the list as it goes
        cmd_f(&ctx, &mut p);
        assert!(box_focused(&ctx, &p), "Ctrl+F focuses the page's box");
        typed(&ctx, &mut p, "weeknd");
        let t = page(&ctx, &mut p);
        assert_eq!(shown(&t), ["Starboy", "Reminder", "Blinding Lights"], "{:?}", names(&t));
        assert!(has(&t, "3 of 8 songs"), "{:?}", names(&t));
        assert_eq!(p.page_text(), "weeknd");
        assert!(p.page_search.clear_rect.is_some(), "× while there is text");

        // what the box keeps is worked out once, not in every frame
        let n = p.page_search.computed;
        page(&ctx, &mut p);
        assert_eq!(p.page_search.computed, n, "nothing worked out again while nothing changed");

        // ---- Play and Shuffle play the songs shown, and only those
        click(&ctx, &mut p, at(&t, "Play").center());
        assert_eq!(queued(&p), sorted(&[&starboy, &reminder, &lights]));
        assert!(!box_focused(&ctx, &p));
        let t = page(&ctx, &mut p);
        click(&ctx, &mut p, at(&t, "Shuffle").center());
        assert_eq!(queued(&p), sorted(&[&starboy, &reminder, &lights]));
        p.toggle_play(); // paused: the bar's texts stay as they are

        // ---- Esc with the keyboard elsewhere clears it, once no window is open (the
        // equalizer window takes the first Esc)
        p.eq_open = true;
        page(&ctx, &mut p);
        key(&ctx, &mut p, egui::Key::Escape, Modifiers::NONE);
        assert!(!p.eq_open && p.page_text() == "weeknd", "Esc closed the window first");
        key(&ctx, &mut p, egui::Key::Escape, Modifiers::NONE);
        let t = page(&ctx, &mut p);
        assert_eq!(p.page_text(), "");
        assert_eq!(shown(&t).len(), 8, "{:?}", names(&t));

        // ---- "AC DC" finds AC/DC; Esc while typing clears it too
        let at_box = p.page_search.box_rect.unwrap().center();
        click(&ctx, &mut p, at_box);
        assert!(box_focused(&ctx, &p), "a click puts the keyboard in the box");
        typed(&ctx, &mut p, "AC DC");
        let t = page(&ctx, &mut p);
        assert_eq!(shown(&t), ["Hells Bells", "Shoot to Thrill"], "{:?}", names(&t));
        assert!(has(&t, "2 of 8 songs"));
        key(&ctx, &mut p, egui::Key::Escape, Modifiers::NONE);
        let t = page(&ctx, &mut p);
        assert_eq!(p.page_text(), "");
        assert_eq!(shown(&t).len(), 8);
        assert!(!box_focused(&ctx, &p));

        // ---- "beyonce" finds Beyoncé; the × clears it
        let at_box = p.page_search.box_rect.unwrap().center();
        click(&ctx, &mut p, at_box);
        typed(&ctx, &mut p, "beyonce");
        let t = page(&ctx, &mut p);
        assert_eq!(shown(&t), ["Formation", "Hold Up"], "{:?}", names(&t));
        let at_x = p.page_search.clear_rect.expect("the ×").center();
        click(&ctx, &mut p, at_x);
        let t = page(&ctx, &mut p);
        assert_eq!(p.page_text(), "");
        assert_eq!(shown(&t).len(), 8);

        // ---- Japanese text matches itself; nothing at all says so
        let at_box = p.page_search.box_rect.unwrap().center();
        click(&ctx, &mut p, at_box);
        typed(&ctx, &mut p, "ヒカル");
        let t = page(&ctx, &mut p);
        assert_eq!(shown(&t), ["初恋"], "{:?}", names(&t));
        assert!(has(&t, "1 of 8 songs"));
        typed(&ctx, &mut p, "zzz");
        let t = page(&ctx, &mut p);
        assert!(shown(&t).is_empty() && has(&t, "0 of 8 songs"), "{:?}", names(&t));
        assert!(has(&t, "Nothing on this page matches “ヒカルzzz”."), "{:?}", names(&t));
        for _ in 0..3 {
            key(&ctx, &mut p, egui::Key::Backspace, Modifiers::NONE);
        }
        assert_eq!(p.page_text(), "ヒカル");
        assert_eq!(p.page_songs(), vec![hatsukoi.clone()], "Play of the bar plays the songs shown");

        // ---- Albums has a box of its own: the cards narrow, by title and artist
        p.go(Page::Albums);
        let t = page(&ctx, &mut p);
        assert_eq!(p.page_text(), "", "each page has its own text");
        for a in ["Starboy", "After Hours", "Lemonade", "Back in Black", "初恋"] {
            assert!(has(&t, a), "{a}: {:?}", names(&t));
        }
        cmd_f(&ctx, &mut p);
        assert!(box_focused(&ctx, &p));
        typed(&ctx, &mut p, "weeknd");
        let t = page(&ctx, &mut p);
        assert!(
            has(&t, "Starboy") && has(&t, "After Hours") && !has(&t, "Lemonade") && !has(&t, "Back in Black"),
            "{:?}",
            names(&t)
        );
        assert!(t.iter().any(|(x, _)| x.starts_with("2 of 5 albums")), "{:?}", names(&t));
        assert_eq!(sorted(&p.page_songs().iter().collect::<Vec<_>>()), sorted(&[&starboy, &reminder, &lights]));

        // ---- the texts are remembered when going to another page and back
        p.go(Page::AllSongs);
        let t = page(&ctx, &mut p);
        assert_eq!(p.page_text(), "ヒカル");
        assert_eq!(shown(&t), ["初恋"]);
        p.go_back();
        let t = page(&ctx, &mut p);
        assert_eq!(p.page, Page::Albums);
        assert_eq!(p.page_text(), "weeknd");
        assert!(t.iter().any(|(x, _)| x.starts_with("2 of 5 albums")));

        // ---- the Genres page's cards
        p.go(Page::Genres);
        page(&ctx, &mut p);
        cmd_f(&ctx, &mut p);
        typed(&ctx, &mut p, "rock");
        let t = page(&ctx, &mut p);
        assert!(has(&t, "Rock") && !has(&t, "Soul") && !has(&t, "Pop") && !has(&t, "J-Pop"), "{:?}", names(&t));
        assert!(t.iter().any(|(s, _)| s.starts_with("1 of 4 genres · ")), "{:?}", names(&t));
        let b = p.page_search.box_rect.unwrap();
        let select = at(&t, "Select");
        assert!(select.right() < b.left() && b.right() <= W, "Select {select:?} beside the box {b:?}");

        // ---- a genre's page: its songs as a song list; Play plays those shown
        p.go(Page::Group("genres", "Soul".into()));
        page(&ctx, &mut p);
        cmd_f(&ctx, &mut p);
        typed(&ctx, &mut p, "remind");
        let t = page(&ctx, &mut p);
        // ("Starboy" is the album's column of the row left)
        assert_eq!(shown(&t), ["Starboy", "Reminder"], "{:?}", names(&t));
        assert!(!has(&t, "After Hours"), "{:?}", names(&t));
        assert!(has(&t, "Genre · 1 of 3 songs"), "{:?}", names(&t));
        let b = p.page_search.box_rect.unwrap();
        for s in ["Play", "Shuffle"] {
            assert!(!at(&t, s).intersects(b) && at(&t, s).right() <= W, "{s} clear of the box");
        }
        click(&ctx, &mut p, at(&t, "Play").center());
        assert_eq!(queued(&p), [reminder.clone()]);
        p.toggle_play();

        // ---- an artist's page: the album cards by title; Play plays the songs of those shown
        p.go(Page::Group("artists", "The Weeknd".into()));
        page(&ctx, &mut p);
        cmd_f(&ctx, &mut p);
        typed(&ctx, &mut p, "after");
        let t = page(&ctx, &mut p);
        assert!(has(&t, "After Hours") && !has(&t, "Starboy"), "{:?}", names(&t));
        assert!(has(&t, "Artist · 1 of 2 albums"), "{:?}", names(&t));
        click(&ctx, &mut p, at(&t, "Play").center());
        assert_eq!(queued(&p), [lights.clone()]);
        p.toggle_play();

        // ---- Folders: the subfolders by name (here the artists' folders of the library folder)
        p.go(Page::Folders(None));
        page(&ctx, &mut p);
        cmd_f(&ctx, &mut p);
        typed(&ctx, &mut p, "beyon");
        let t = page(&ctx, &mut p);
        assert!(has(&t, "Beyoncé") && !has(&t, "The Weeknd") && !has(&t, "AC-DC"), "{:?}", names(&t));
        assert!(has(&t, "1 of 4 folders"), "{:?}", names(&t));

        // ---- every page that lists things has its box at the top right; the others have none
        let album = p.lib.albums.iter().find(|a| a.title == "Lemonade").unwrap().key.clone();
        let pid = p.state.create_playlist("Road Trip", &[formation.clone(), bells.clone()], 1.0);
        let with_box = [
            Page::AllSongs,
            Page::Folders(None),
            Page::Albums,
            Page::Album(album),
            Page::Artists,
            Page::AlbumArtists,
            Page::Genres,
            Page::Years,
            Page::Composers,
            Page::Group("artists", "Beyoncé".into()),
            Page::Group("years", "Unknown Year".into()),
            Page::Playlists,
            Page::Playlist(pid.clone()),
            Page::Liked,
            Page::Disliked,
            Page::RecentlyPlayed,
            Page::Recent,
            Page::MostPlayed,
            Page::GenrePlays("Pop".into()),
            Page::Moods,
            Page::Mood("mood", "Happy".into()),
            Page::ForYou,
            Page::Mix("favourites".into()),
        ];
        for pg in with_box {
            p.go(pg.clone());
            let t = page(&ctx, &mut p);
            let b = p.page_search.box_rect.unwrap_or_else(|| panic!("no box on {pg:?}: {:?}", names(&t)));
            assert!(b.right() <= W - 20.0 && b.left() > W / 2.0 && b.top() < 130.0, "{pg:?}: {b:?}");
            assert!(has_box(&pg));
        }
        p.go(Page::Playlist(pid));
        page(&ctx, &mut p);
        cmd_f(&ctx, &mut p);
        typed(&ctx, &mut p, "thrill");
        let t = page(&ctx, &mut p);
        assert!(
            !has(&t, "Hells Bells") && has(&t, "0 of 2 songs") && has(&t, "Nothing on this page matches “thrill”."),
            "{:?}",
            names(&t)
        );
        for pg in [Page::Library, Page::Stats, Page::Settings, Page::NowPlaying] {
            p.go(pg.clone());
            page(&ctx, &mut p);
            assert!(p.page_search.box_rect.is_none() && !has_box(&pg), "{pg:?} has no box");
        }

        // ---- a page without a box: Ctrl/Cmd+F goes to the sidebar's search
        p.go(Page::Library);
        page(&ctx, &mut p);
        cmd_f(&ctx, &mut p);
        #[allow(deprecated)]
        let sidebar = egui::Id::new("player-search");
        assert!(ctx.memory(|m| m.has_focus(sidebar)));
        assert_eq!(p.page_text(), "");
        key(&ctx, &mut p, egui::Key::Escape, Modifiers::NONE);

        // ---- Japanese
        i18n::set_thread_language("ja");
        p.go(Page::AllSongs);
        let t = page(&ctx, &mut p);
        assert_eq!(shown(&t), ["初恋"]);
        assert!(has(&t, "8曲中1曲"), "{:?}", names(&t));
        let at_x = p.page_search.clear_rect.expect("the ×").center();
        click(&ctx, &mut p, at_x);
        let t = page(&ctx, &mut p);
        assert!(has(&t, "絞り込み"), "the hint: {:?}", names(&t));
        cmd_f(&ctx, &mut p);
        typed(&ctx, &mut p, "weeknd");
        let t = page(&ctx, &mut p);
        assert_eq!(shown(&t), ["Starboy", "Reminder", "Blinding Lights"]);
        assert!(has(&t, "8曲中3曲"), "{:?}", names(&t));
        assert!(at(&t, "再生").right() <= W && at(&t, "シャッフル").right() <= W);
        p.go(Page::Albums);
        let t = page(&ctx, &mut p);
        assert!(t.iter().any(|(x, _)| x.starts_with("アルバム5枚中2枚")), "{:?}", names(&t));
        p.go(Page::Genres);
        let t = page(&ctx, &mut p);
        assert!(t.iter().any(|(s, _)| s.starts_with("4ジャンル中1ジャンル · ")), "{:?}", names(&t));
        let b = p.page_search.box_rect.unwrap();
        assert!(at(&t, "選択").right() < b.left() && b.right() <= W);
        p.go(Page::Group("genres", "Soul".into()));
        let t = page(&ctx, &mut p);
        assert!(has(&t, "ジャンル · 3曲中1曲"), "{:?}", names(&t));
        let b = p.page_search.box_rect.unwrap();
        for s in ["再生", "シャッフル"] {
            assert!(!at(&t, s).intersects(b) && at(&t, s).right() <= W, "{s} clear of the box");
        }
        p.go(Page::Group("artists", "The Weeknd".into()));
        let t = page(&ctx, &mut p);
        assert!(has(&t, "アーティスト · アルバム2枚中1枚"), "{:?}", names(&t));
        key(&ctx, &mut p, egui::Key::Escape, Modifiers::NONE);
        let t = page(&ctx, &mut p);
        assert!(has(&t, "After Hours") && has(&t, "Starboy"), "Esc cleared it: {:?}", names(&t));
        i18n::set_thread_language("en");
        let _ = (formation, hold, bells, thrill);
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
