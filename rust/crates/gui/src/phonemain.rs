//! The Mainstream theme's own phone layout (APK 1.1; the user's design of 2026-12-14, with a
//! streaming app's screens as the idea only): "Left to right tab: Home, search, my library, eq
//! and create. Home top tab is all (top playlist, recent songs, recent artist), music only tab,
//! audio book tab. Search should have search bar and underneath songs and audiobook buttons. My
//! library displays favourite songs folder (jacket), recently added, recently played artist,
//! recently played songs. Top tab when pressed displays playlist, album artist. Don't forget the
//! search bar on top. EQ, follow default. When pressing + button it opens up create playlists
//! button." Answers of the same day: Home's top playlists are the ones played most; Search's
//! Songs button is the songs without the audiobooks; My Library's chips are Playlists, Albums and
//! Artists; Create also offers a mood ("Also mood please"; the user's choice: it opens the Moods
//! page); the profile picture opens the side drawer.
//!
//! While the Mainstream layout is in use on a phone (`Layout::mainstream()`), the tabs at the
//! foot are `MAIN_TABS` instead of the chosen `phone_tabs`. Home, Search and My Library are drawn
//! here, each under a row with the profile picture at its left, which opens the side drawer (every
//! page of the app and Settings, so nothing is out of reach); EQ is the phone's EQ tab; Create
//! pops out its card above the tabs. The full-screen player is `phonemainplayer.rs`.

use std::collections::{HashMap, HashSet};

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Ui};
use realhires::{i18n, tr};

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::pages::elided;
use crate::player::{Page, Player};

/// The Mainstream layout's tabs on a phone, left to right (the user's order). Create opens a
/// pop-out card, not a page.
pub const MAIN_TABS: [&str; 5] = ["home", "search", "library", "eq", "create"];

/// A Mainstream tab's name under its icon (the user's words: Home, Search, My Library, EQ and
/// Create).
pub fn main_tab_label(key: &str) -> String {
    match key {
        "library" => tr!("My Library").to_string(),
        "create" => tr!("Create").to_string(),
        k => crate::phone::phone_tab_label(k),
    }
}

/// Home's chips: everything, music only, audiobooks only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HomeChip {
    #[default]
    All,
    Music,
    Audiobooks,
}

/// My Library's chips (none chosen: the overview).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibChip {
    Playlists,
    Albums,
    Artists,
}

/// What Home and My Library list, worked out once per change of the history, the library, the
/// audiobooks or the playlists (`Player::main_lists()`).
#[derive(Clone, Default)]
pub struct MainLists {
    /// playlist ids, the most played first (plays of their songs), then the others
    pub top_playlists: Vec<String>,
    /// songs played last, newest first: all of them, music only, audiobooks only
    pub recent: Vec<String>,
    pub recent_music: Vec<String>,
    /// artists of the songs played last, newest first: all, music only
    pub artists: Vec<String>,
    pub artists_music: Vec<String>,
    /// albums holding audiobooks, played last first, then the others
    pub books: Vec<usize>,
}

/// The Mainstream phone layout's state (`Phone::main`).
#[derive(Default)]
pub struct MainUi {
    pub home_chip: HomeChip,
    pub lib_chip: Option<LibChip>,
    /// My Library's search box
    pub lib_query: String,
    /// Create's card is open
    pub create: bool,
    /// the full-screen player shows its picture with only the song, the position and the line
    /// being sung over it (a tap on the picture, `phonemainplayer.rs`)
    pub clean: bool,
    lists: Option<((u64, u64, u64, usize), MainLists)>,
    /// My Library's list for a chip or a search: (chip, words, library, playlists) → rows
    rows: Option<((Option<LibChip>, String, u64, usize), Vec<LibRow>)>,
    /// where things were drawn last (tests): "chip:all", "tile:songs", "liked", "create:playlist",
    /// "playlist:<id>", "artist:<name>", "album:<key>", "song:<path>"…
    pub hits: Vec<(String, Rect)>,
}

impl MainUi {
    #[cfg(test)]
    pub fn hit(&self, key: &str) -> Option<Rect> {
        self.hits.iter().find(|(k, _)| k == key).map(|(_, r)| *r)
    }
}

/// A row of My Library's lists.
#[derive(Clone, Debug, PartialEq)]
enum LibRow {
    Liked,
    Playlist(String),
    Album(usize),
    Artist(usize),
}

/// The height of a row of My Library's lists, and of a song's row on Home.
const ROW: f32 = 68.0;
/// A card of the rows that move sideways.
const CARD: f32 = 140.0;
const GAP: f32 = 12.0;
/// How many songs Home's Recent Songs and My Library's Recently Played Songs show.
const RECENT_ROWS: usize = 5;
const LIB_RECENT_ROWS: usize = 10;

impl Player {
    /// The Mainstream layout is in use on a phone.
    pub(crate) fn main_phone(&self) -> bool {
        self.state.layout.mainstream()
    }

    /// The tabs at a phone's foot: `MAIN_TABS` in the Mainstream layout, else the chosen ones.
    pub(crate) fn phone_tabs(&self) -> Vec<String> {
        if self.main_phone() {
            MAIN_TABS.iter().map(|k| k.to_string()).collect()
        } else {
            self.state.layout.phone_tabs.clone()
        }
    }

    /// Home's and My Library's lists (see `MainLists`).
    fn main_lists(&mut self) -> MainLists {
        let key = (self.history_gen, self.lib.gen, self.autolists.gen, self.state.playlists.iter().map(|p| p.songs.len() + 1).sum());
        if let Some((k, v)) = &self.phone.main.lists {
            if *k == key {
                return v.clone();
            }
        }
        let recent: Vec<String> = self.recently_played().into_iter().map(|(p, _)| p).filter(|p| self.lib.has(p)).collect();
        let books: HashSet<String> = self.audiobook_songs().into_iter().collect();
        let recent_music: Vec<String> = recent.iter().filter(|p| !books.contains(*p)).cloned().collect();
        // the playlists by the plays of their songs
        let mut plays: HashMap<String, usize> = HashMap::new();
        if let Some(h) = &self.history {
            for p in h.plays(0.0, None) {
                *plays.entry(p.path).or_default() += 1;
            }
        }
        let mut lists: Vec<(String, usize, f64)> =
            self.state.playlists.iter().map(|l| (l.id.clone(), l.songs.iter().map(|s| plays.get(s).copied().unwrap_or(0)).sum(), l.created)).collect();
        lists.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.total_cmp(&a.2)));
        let artists_of = |songs: &[String]| -> Vec<String> {
            let mut seen = HashSet::new();
            let mut out = vec![];
            for p in songs {
                let Some(t) = self.lib.track(p) else { continue };
                for a in self.lib.artists_of(t) {
                    if self.lib.find_group("artists", &a).is_some() && seen.insert(a.clone()) {
                        out.push(a);
                    }
                }
                if out.len() >= 20 {
                    break;
                }
            }
            out
        };
        let artists = artists_of(&recent);
        let artists_music = artists_of(&recent_music);
        let mut book_albums = self.audiobook_albums();
        let order: HashMap<String, usize> = recent.iter().enumerate().rev().filter_map(|(i, p)| self.lib.album_of(p).map(|a| (a.key.clone(), i))).collect();
        book_albums.sort_by_key(|&a| order.get(&self.lib.albums[a].key).copied().unwrap_or(usize::MAX));
        let v = MainLists {
            top_playlists: lists.into_iter().map(|(id, _, _)| id).collect(),
            recent,
            recent_music,
            artists,
            artists_music,
            books: book_albums,
        };
        self.phone.main.lists = Some((key, v.clone()));
        v
    }

    /// The row at the top of Home, Search and My Library: the profile picture at the left (a tap
    /// opens the side drawer, holding it switches the profile), then `rest`.
    fn main_head(&mut self, ui: &mut Ui, pal: &Palette, rest: impl FnOnce(&mut Self, &mut Ui)) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            self.phone_avatar(ui, pal);
            rest(self, ui);
        });
        ui.add_space(10.0);
    }

    /// A row of chips; the index of the one tapped.
    fn main_chips(&mut self, ui: &mut Ui, pal: &Palette, chips: &[(&str, &str, bool)]) -> Option<usize> {
        let mut tapped = None;
        for (i, (key, label, on)) in chips.iter().enumerate() {
            let g = ui.painter().layout_no_wrap(label.to_string(), look::text(14.5), if *on { pal.on_accent } else { pal.text });
            let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 28.0, 34.0), Sense::click());
            let fill = if *on { pal.accent } else { pal.lcd };
            ui.painter().rect_filled(r, CornerRadius::same(17), fill);
            ui.painter().galley(r.center() - g.size() / 2.0, g, pal.text);
            self.phone.main.hits.push((format!("chip:{key}"), r));
            if resp.clicked() {
                tapped = Some(i);
            }
        }
        tapped
    }

    /// Home in the Mainstream layout: chips for everything, music only and audiobooks, then the
    /// playlists played most, the songs played last and their artists (or the audiobooks).
    pub(crate) fn main_home(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone.main.hits.clear();
        self.phone.home.clear();
        let chip = self.phone.main.home_chip;
        self.main_head(ui, pal, |p, ui| {
            let chips = [
                ("all", tr!("All"), chip == HomeChip::All),
                ("music", tr!("Music"), chip == HomeChip::Music),
                ("audiobooks", tr!("Audiobooks"), chip == HomeChip::Audiobooks),
            ];
            if let Some(i) = p.main_chips(ui, pal, &chips) {
                p.phone.main.home_chip = [HomeChip::All, HomeChip::Music, HomeChip::Audiobooks][i];
            }
        });
        let lists = self.main_lists();
        egui::ScrollArea::vertical().id_salt(("main-home", chip as u8)).auto_shrink([false, false]).show(ui, |ui| {
            self.library_empty_hint(ui, pal);
            let width = ui.available_width();
            match chip {
                HomeChip::All | HomeChip::Music => {
                    if !lists.top_playlists.is_empty() {
                        section(ui, pal, tr!("Top Playlists"));
                        self.main_playlist_row(ui, pal, &lists.top_playlists, width);
                    }
                    let (recent, artists) =
                        if chip == HomeChip::Music { (&lists.recent_music, &lists.artists_music) } else { (&lists.recent, &lists.artists) };
                    if !recent.is_empty() {
                        section(ui, pal, tr!("Recent Songs"));
                        let shown: Vec<String> = recent.iter().take(RECENT_ROWS).cloned().collect();
                        self.main_song_rows(ui, pal, &shown, "Recent Songs");
                    }
                    if !artists.is_empty() {
                        section(ui, pal, tr!("Recent Artists"));
                        self.main_artist_row(ui, pal, artists, width);
                    }
                    if lists.top_playlists.is_empty() && recent.is_empty() && !self.lib.tracks.is_empty() {
                        ui.add_space(12.0);
                        ui.label(RichText::new(tr!("Songs you play and your playlists show here.")).color(pal.secondary));
                    }
                }
                HomeChip::Audiobooks => {
                    if lists.books.is_empty() {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(tr!("No audiobooks yet. A song's menu has Add to Audiobooks under More.")).color(pal.secondary),
                        );
                    } else {
                        section(ui, pal, tr!("Audiobooks"));
                        self.main_album_grid(ui, pal, &lists.books, width);
                    }
                }
            }
            ui.add_space(16.0);
        });
    }

    /// Search in the Mainstream layout: its title, the search box and, before anything is typed,
    /// a button for the songs and one for the audiobooks; then the results.
    pub(crate) fn main_search(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone.main.hits.clear();
        self.main_head(ui, pal, |_, ui| {
            ui.label(RichText::new(tr!("Search")).font(look::title(26.0)).color(pal.text));
        });
        self.phone_search_field(ui);
        ui.add_space(12.0);
        if !self.search.trim().is_empty() {
            self.search_page(ui, pal);
            return;
        }
        let width = ui.available_width();
        let w = (width - GAP) / 2.0;
        let (row, _) = ui.allocate_exact_size(vec2(width, 92.0), Sense::hover());
        let books = self.audiobook_songs();
        let songs = {
            let book: HashSet<&str> = books.iter().map(String::as_str).collect();
            self.lib.tracks.iter().find(|t| !book.contains(t.path.as_str())).map(|t| vec![t.path.clone()]).unwrap_or_default()
        };
        let books: Vec<String> = books.into_iter().take(1).collect();
        let tiles = [
            ("songs", tr!("Songs"), pal.accent, Page::AllSongs, songs),
            ("audiobooks", tr!("Audiobooks"), Color32::from_rgb(0x3a, 0x4f, 0xb0), Page::Audiobooks, books),
        ];
        let mut go = None;
        for (i, (key, label, colour, page, paths)) in tiles.into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(row.left() + i as f32 * (w + GAP), row.top()), vec2(w, row.height()));
            let resp = ui.interact(r, ui.scope_id().with(("main-tile", key)), Sense::click());
            let painter = ui.painter_at(r);
            painter.rect_filled(r, CornerRadius::same(10), colour);
            // a tilted jacket at the bottom right, as a hint of what is inside
            if let Some(first) = paths.first() {
                if let Some(a) = self.lib.album_of(first).map(|a| a.key.clone()).and_then(|k| self.lib.album_index.get(&k).copied()) {
                    let tex = self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]);
                    let side = r.height() * 0.62;
                    let jr = Rect::from_min_size(pos2(r.right() - side + 6.0, r.bottom() - side + 8.0), vec2(side, side));
                    crate::player::cover(&painter, jr, tex.as_ref(), label, 6);
                }
            }
            painter.text(r.left_top() + vec2(12.0, 12.0), Align2::LEFT_TOP, label, look::title(18.0), Color32::WHITE);
            if resp.is_pointer_button_down_on() {
                painter.rect_filled(r, CornerRadius::same(10), Color32::from_black_alpha(50));
            }
            self.phone.main.hits.push((format!("tile:{key}"), r));
            if resp.clicked() {
                go = Some(page);
            }
        }
        if let Some(page) = go {
            self.go(page);
        }
    }

    /// My Library in the Mainstream layout: its title, a search box and chips for the playlists,
    /// albums and artists; without a chip or words, Favourite Songs, Recently Added, the artists
    /// and the songs played last.
    pub(crate) fn main_library(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone.main.hits.clear();
        self.main_head(ui, pal, |_, ui| {
            ui.label(RichText::new(tr!("My Library")).font(look::title(26.0)).color(pal.text));
        });
        let search = egui::TextEdit::singleline(&mut self.phone.main.lib_query)
            .id(egui::Id::new("main-library-search"))
            .hint_text(tr!("Search in My Library"))
            .desired_width(f32::INFINITY)
            .font(look::text(16.0))
            .margin(egui::Margin::symmetric(10, 9));
        let r = ui.add(search);
        self.phone.main.hits.push(("library_search".into(), r.rect));
        ui.add_space(10.0);
        let chip = self.phone.main.lib_chip;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let chips = [
                ("playlists", tr!("Playlists"), chip == Some(LibChip::Playlists)),
                ("albums", tr!("Albums"), chip == Some(LibChip::Albums)),
                ("artists", tr!("Artists"), chip == Some(LibChip::Artists)),
            ];
            if let Some(i) = self.main_chips(ui, pal, &chips) {
                let tapped = [LibChip::Playlists, LibChip::Albums, LibChip::Artists][i];
                // a tap on the chosen chip goes back to the overview
                self.phone.main.lib_chip = if chip == Some(tapped) { None } else { Some(tapped) };
            }
        });
        ui.add_space(8.0);
        let query = self.phone.main.lib_query.trim().to_string();
        if chip.is_some() || !query.is_empty() {
            let rows = self.main_lib_rows(chip, &query);
            self.main_lib_list(ui, pal, &rows);
            return;
        }
        let lists = self.main_lists();
        egui::ScrollArea::vertical().id_salt("main-library").auto_shrink([false, false]).show(ui, |ui| {
            self.library_empty_hint(ui, pal);
            let width = ui.available_width();
            self.main_lib_row(ui, pal, &LibRow::Liked, width);
            let recent: Vec<usize> = self.lib.recent.iter().take(20).copied().collect();
            if !recent.is_empty() {
                section(ui, pal, tr!("Recently Added"));
                self.main_album_row(ui, pal, &recent, width);
            }
            if !lists.artists.is_empty() {
                section(ui, pal, tr!("Recently Played Artists"));
                self.main_artist_row(ui, pal, &lists.artists, width);
            }
            if !lists.recent.is_empty() {
                section(ui, pal, tr!("Recently Played Songs"));
                let shown: Vec<String> = lists.recent.iter().take(LIB_RECENT_ROWS).cloned().collect();
                self.main_song_rows(ui, pal, &shown, "Recently Played");
            }
            ui.add_space(16.0);
        });
    }

    /// My Library's rows for a chip and the words in its box (worked out once per change).
    fn main_lib_rows(&mut self, chip: Option<LibChip>, query: &str) -> Vec<LibRow> {
        let key = (chip, query.to_string(), self.lib.gen, self.state.playlists.len());
        if let Some((k, v)) = &self.phone.main.rows {
            if *k == key {
                return v.clone();
            }
        }
        let words = realhires::pyunicode::casefold(query);
        let has = |name: &str| words.is_empty() || realhires::pyunicode::casefold(name).contains(&words);
        let mut rows = vec![];
        if chip.is_none_or(|c| c == LibChip::Playlists) {
            if has(tr!("Liked Songs")) {
                rows.push(LibRow::Liked);
            }
            rows.extend(self.state.playlists.iter().filter(|l| has(&l.name)).map(|l| LibRow::Playlist(l.id.clone())));
        }
        if chip.is_none_or(|c| c == LibChip::Albums) {
            let order: Vec<usize> = if chip.is_some() && words.is_empty() { self.lib.recent.clone() } else { (0..self.lib.albums.len()).collect() };
            rows.extend(order.into_iter().filter(|&a| has(&self.lib.albums[a].title) || has(&self.lib.albums[a].artist)).map(LibRow::Album));
        }
        if chip.is_none_or(|c| c == LibChip::Artists) {
            rows.extend((0..self.lib.artists.len()).filter(|&i| has(&self.lib.artists[i].name)).map(LibRow::Artist));
        }
        self.phone.main.rows = Some((key, rows.clone()));
        rows
    }

    /// My Library's list: a row per playlist, album or artist, only the rows on screen drawn.
    fn main_lib_list(&mut self, ui: &mut Ui, pal: &Palette, rows: &[LibRow]) {
        if rows.is_empty() {
            ui.add_space(12.0);
            ui.label(RichText::new(tr!("Nothing in your library matches.")).color(pal.secondary));
            return;
        }
        let width = ui.available_width();
        egui::ScrollArea::vertical().id_salt("main-library-list").auto_shrink([false, false]).show_rows(ui, ROW, rows.len(), |ui, range| {
            for row in &rows[range] {
                self.main_lib_row(ui, pal, row, width);
            }
        });
    }

    /// A row of My Library: its picture (round for an artist), its name and what it is.
    fn main_lib_row(&mut self, ui: &mut Ui, pal: &Palette, row: &LibRow, width: f32) {
        let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let pic = Rect::from_min_size(pos2(rect.left(), rect.top() + 4.0), vec2(ROW - 8.0, ROW - 8.0));
        let painter = ui.painter_at(rect);
        let (title, small, key, page) = match row {
            LibRow::Liked => {
                liked_jacket(&painter, pic, pal);
                let n = self.state.liked.len();
                (tr!("Liked Songs").to_string(), format!("{} · {}", tr!("Playlist"), crate::player::plural(n, "song")), "liked".to_string(), Page::Liked)
            }
            LibRow::Playlist(id) => {
                let Some(l) = self.state.playlists.iter().find(|l| l.id == *id).cloned() else { return };
                self.playlist_cover(&painter, pic, &l.id, &l.songs, &l.name, 6);
                (l.name.clone(), format!("{} · {}", tr!("Playlist"), crate::player::plural(l.songs.len(), "song")), format!("playlist:{id}"), Page::Playlist(id.clone()))
            }
            LibRow::Album(a) => {
                let album = &self.lib.albums[*a];
                let (key, title, artist) = (album.key.clone(), album.title.clone(), album.artist.clone());
                let tex = self.covers.get(&key, &self.lib.album_paths[*a]);
                crate::player::cover(&painter, pic, tex.as_ref(), &title, 6);
                (i18n::tr_name(&title).to_string(), format!("{} · {}", tr!("Album"), i18n::tr_name(&artist)), format!("album:{key}"), Page::Album(key))
            }
            LibRow::Artist(i) => {
                let name = self.lib.artists[*i].name.clone();
                self.main_artist_picture(&painter, pic, &name);
                (i18n::tr_name(&name).to_string(), tr!("Artist").to_string(), format!("artist:{name}"), Page::Group("artists", name))
            }
        };
        if resp.is_pointer_button_down_on() {
            painter.rect_filled(rect, CornerRadius::same(8), pal.row_hover);
        }
        let x = pic.right() + 14.0;
        let g = elided(ui, &title, look::text(16.0), pal.text, rect.right() - x - 4.0);
        painter.galley(pos2(x, rect.center().y - g.size().y - 1.0), g, pal.text);
        let g = elided(ui, &small, look::text(13.0), pal.secondary, rect.right() - x - 4.0);
        painter.galley(pos2(x, rect.center().y + 3.0), g, pal.secondary);
        self.phone.main.hits.push((key, rect));
        if resp.clicked() {
            self.go(page);
        }
    }

    /// The playlists as cards in a row that moves sideways; a tap opens one.
    fn main_playlist_row(&mut self, ui: &mut Ui, pal: &Palette, ids: &[String], width: f32) {
        let lists: Vec<_> = ids.iter().filter_map(|id| self.state.playlists.iter().find(|l| l.id == *id).cloned()).collect();
        let mut open = None;
        let (row, painter, off) = self.main_row(ui, "main-playlists", lists.len(), width, 26.0);
        for (i, l) in lists.iter().enumerate() {
            let r = Rect::from_min_size(pos2(row.left() + i as f32 * (CARD + GAP) - off, row.top()), vec2(CARD, CARD));
            let card = r.union(Rect::from_min_size(r.left_bottom(), vec2(CARD, 26.0)));
            if !card.intersects(row) {
                continue;
            }
            self.playlist_cover(&painter, r, &l.id, &l.songs, &l.name, 8);
            let g = elided(ui, &l.name, look::title(14.0), pal.text, CARD);
            painter.galley(pos2(r.left(), r.bottom() + 6.0), g, pal.text);
            if self.main_card(ui, &painter, card.intersect(row), r, 8, format!("playlist:{}", l.id)) {
                open = Some(l.id.clone());
            }
        }
        if let Some(id) = open {
            self.go(Page::Playlist(id));
        }
    }

    /// Artists as round pictures in a row that moves sideways; a tap opens the artist's page.
    fn main_artist_row(&mut self, ui: &mut Ui, pal: &Palette, names: &[String], width: f32) {
        let mut open = None;
        let (row, painter, off) = self.main_row(ui, "main-artists", names.len(), width, 26.0);
        for (i, name) in names.iter().enumerate() {
            let r = Rect::from_min_size(pos2(row.left() + i as f32 * (CARD + GAP) - off, row.top()), vec2(CARD, CARD));
            let card = r.union(Rect::from_min_size(r.left_bottom(), vec2(CARD, 26.0)));
            if !card.intersects(row) {
                continue;
            }
            self.main_artist_picture(&painter, r, name);
            let g = elided(ui, &i18n::tr_name(name), look::title(14.0), pal.text, CARD);
            painter.galley(pos2(r.center().x - g.size().x / 2.0, r.bottom() + 6.0), g, pal.text);
            if self.main_card(ui, &painter, card.intersect(row), r, (CARD / 2.0) as u8, format!("artist:{name}")) {
                open = Some(name.clone());
            }
        }
        if let Some(name) = open {
            self.go(Page::Group("artists", name));
        }
    }

    /// Albums as jackets in a row that moves sideways; a tap opens the album.
    fn main_album_row(&mut self, ui: &mut Ui, pal: &Palette, albums: &[usize], width: f32) {
        let mut open = None;
        let (row, painter, off) = self.main_row(ui, "main-albums", albums.len(), width, 44.0);
        for (i, &a) in albums.iter().enumerate() {
            let r = Rect::from_min_size(pos2(row.left() + i as f32 * (CARD + GAP) - off, row.top()), vec2(CARD, CARD));
            let card = r.union(Rect::from_min_size(r.left_bottom(), vec2(CARD, 44.0)));
            if !card.intersects(row) {
                continue;
            }
            if let Some(key) = self.main_album_card(ui, pal, &painter, r, card.intersect(row), a) {
                open = Some(key);
            }
        }
        if let Some(key) = open {
            self.go(Page::Album(key));
        }
    }

    /// Albums as a grid of jackets, two across; a tap opens the album.
    fn main_album_grid(&mut self, ui: &mut Ui, pal: &Palette, albums: &[usize], width: f32) {
        let side = (width - GAP) / 2.0;
        let mut open = None;
        for pair in albums.chunks(2) {
            let (row, _) = ui.allocate_exact_size(vec2(width, side + 44.0 + GAP), Sense::hover());
            if !ui.is_rect_visible(row) {
                continue;
            }
            let painter = ui.painter_at(row);
            for (i, &a) in pair.iter().enumerate() {
                let r = Rect::from_min_size(pos2(row.left() + i as f32 * (side + GAP), row.top()), vec2(side, side));
                let card = r.union(Rect::from_min_size(r.left_bottom(), vec2(side, 44.0)));
                if let Some(key) = self.main_album_card(ui, pal, &painter, r, card, a) {
                    open = Some(key);
                }
            }
        }
        if let Some(key) = open {
            self.go(Page::Album(key));
        }
    }

    /// An album's jacket with its title and artist under it; its key when tapped.
    fn main_album_card(&mut self, ui: &mut Ui, pal: &Palette, painter: &egui::Painter, r: Rect, card: Rect, a: usize) -> Option<String> {
        let album = &self.lib.albums[a];
        let (key, title, artist) = (album.key.clone(), album.title.clone(), album.artist.clone());
        let tex = self.covers.get(&key, &self.lib.album_paths[a]);
        crate::player::cover(painter, r, tex.as_ref(), &title, 8);
        let g = elided(ui, &i18n::tr_name(&title), look::title(14.0), pal.text, r.width());
        painter.galley(pos2(r.left(), r.bottom() + 6.0), g, pal.text);
        let g = elided(ui, &i18n::tr_name(&artist), look::text(12.5), pal.secondary, r.width());
        painter.galley(pos2(r.left(), r.bottom() + 25.0), g, pal.secondary);
        self.main_card(ui, painter, card, r, 8, format!("album:{key}")).then_some(key)
    }

    /// The space of a row of cards that moves sideways: its rect, a painter clipped to it and
    /// how far it is moved.
    fn main_row(&mut self, ui: &mut Ui, id: &str, n: usize, width: f32, under: f32) -> (Rect, egui::Painter, f32) {
        let (row, _) = ui.allocate_exact_size(vec2(width, CARD + under), Sense::hover());
        let content = n as f32 * (CARD + GAP) - GAP;
        let off = crate::phone::sideways(ui, ui.scope_id().with(id), row, content, None, &mut self.phone.no_swipe);
        (row, ui.painter_at(row), off)
    }

    /// A card's tap (darkening its picture while pressed), noted under `key` for tests.
    fn main_card(&mut self, ui: &mut Ui, painter: &egui::Painter, card: Rect, pic: Rect, radius: u8, key: String) -> bool {
        let resp = ui.interact(card, ui.scope_id().with(("main-card", &key)), Sense::click());
        if resp.is_pointer_button_down_on() {
            painter.rect_filled(pic, CornerRadius::same(radius), Color32::from_black_alpha(50));
        }
        self.phone.main.hits.push((key, pic));
        resp.clicked()
    }

    /// An artist's round picture: the cover of their latest album.
    fn main_artist_picture(&mut self, painter: &egui::Painter, r: Rect, name: &str) {
        let albums = self.lib.find_group("artists", name).and_then(|i| self.lib.group_albums.get("artists").and_then(|v| v.get(i)).cloned()).unwrap_or_default();
        let one = self.latest_album(&albums);
        let tex = one.and_then(|a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]));
        crate::player::cover(painter, r, tex.as_ref(), name, (r.width() / 2.0).min(255.0) as u8);
    }

    /// Songs as rows: the cover, the title (in the accent colour while it plays) over the
    /// artist, and ⋮ with the song's menu; a tap plays the rows from that song.
    fn main_song_rows(&mut self, ui: &mut Ui, pal: &Palette, songs: &[String], name: &str) {
        let width = ui.available_width();
        let now = self.now.as_ref().map(|n| n.path.clone());
        let mut play = None;
        for path in songs {
            let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
            let Some(t) = self.lib.track(path).cloned() else { continue };
            let painter = ui.painter_at(rect);
            if resp.is_pointer_button_down_on() {
                painter.rect_filled(rect, CornerRadius::same(8), pal.row_hover);
            }
            let pic = Rect::from_min_size(pos2(rect.left(), rect.top() + 6.0), vec2(ROW - 12.0, ROW - 12.0));
            let album = self.lib.album_index.get(&t.song().album_key()).copied();
            let tex = album.and_then(|a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]));
            crate::player::cover(&painter, pic, tex.as_ref(), &t.display_album(), 4);
            let more_rect = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(40.0, 44.0));
            let x = pic.right() + 14.0;
            let colour = if now.as_deref() == Some(path.as_str()) { pal.accent } else { pal.text };
            let g = elided(ui, &i18n::tr_name(&t.display_title()), look::text(16.0), colour, more_rect.left() - x);
            painter.galley(pos2(x, rect.center().y - g.size().y - 1.0), g, colour);
            let g = elided(ui, &i18n::tr_name(&t.display_artist()), look::text(13.0), pal.secondary, more_rect.left() - x);
            painter.galley(pos2(x, rect.center().y + 3.0), g, pal.secondary);
            let more = ui.interact(more_rect, ui.scope_id().with(("main-song-more", name, path)), Sense::click());
            icons::paint(&painter, Rect::from_center_size(more_rect.center(), vec2(20.0, 20.0)), Icon::More, pal.secondary);
            self.phone_song_popup(&more, pal, path, songs, false);
            self.phone.main.hits.push((format!("song:{path}"), rect));
            if resp.clicked() {
                play = Some(path.clone());
            }
        }
        if let Some(path) = play {
            self.play_list(songs.to_vec(), Some(&path), name);
        }
    }

    /// Create's card, popping out above the tabs (the user's words: "When pressing + button it
    /// opens up create playlists button", and "Also mood please", a mood opening the Moods page):
    /// Playlist (New Playlist…) and Mood; a tap beside it, Create's tab again or the back gesture
    /// closes it.
    pub(crate) fn main_create_card(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.phone.main.create {
            return;
        }
        let screen = ctx.content_rect();
        let bottom = screen.bottom() - crate::phone::NAV_BAR - 8.0;
        let row_h = 76.0;
        let card = Rect::from_min_max(pos2(screen.left() + 12.0, bottom - 2.0 * row_h - 20.0), pos2(screen.right() - 12.0, bottom));
        let mut chosen = None;
        egui::Area::new(egui::Id::new("main-create")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            ui.set_min_size(screen.size());
            // the shade over the page, not over the tabs (Create's tab closes it again)
            let shade_rect = Rect::from_min_max(screen.min, pos2(screen.right(), screen.bottom() - crate::phone::NAV_BAR));
            let shade = ui.interact(shade_rect, ui.scope_id().with("shade"), Sense::click());
            ui.painter().rect_filled(shade_rect, CornerRadius::ZERO, Color32::from_black_alpha(150));
            ui.painter().rect_filled(card, CornerRadius::same(18), pal.sidebar);
            // (the card takes the taps between its rows, not the shade under it)
            ui.interact(card, ui.scope_id().with("card"), Sense::click());
            let rows = [
                ("create:playlist", Icon::Playlist, tr!("Playlist"), tr!("Make a playlist of your songs")),
                ("create:mood", Icon::Mood, tr!("Mood"), tr!("Open the moods and add songs to them")),
            ];
            for (i, (key, icon, title, note)) in rows.into_iter().enumerate() {
                let row = Rect::from_min_size(pos2(card.left() + 10.0, card.top() + 10.0 + i as f32 * row_h), vec2(card.width() - 20.0, row_h));
                let resp = ui.interact(row, ui.scope_id().with(key), Sense::click());
                if resp.is_pointer_button_down_on() {
                    ui.painter().rect_filled(row, CornerRadius::same(12), pal.row_hover);
                }
                let c = pos2(row.left() + 34.0, row.center().y);
                ui.painter().circle_filled(c, 26.0, pal.lcd);
                icons::paint(ui.painter(), Rect::from_center_size(c, vec2(26.0, 26.0)), icon, pal.text);
                let x = c.x + 40.0;
                let g = elided(ui, title, look::title(17.0), pal.text, row.right() - x);
                ui.painter().galley(pos2(x, row.center().y - g.size().y - 2.0), g, pal.text);
                let g = elided(ui, note, look::text(13.5), pal.secondary, row.right() - x);
                ui.painter().galley(pos2(x, row.center().y + 3.0), g, pal.secondary);
                self.phone.main.hits.push((key.into(), row));
                if resp.clicked() {
                    chosen = Some(key);
                }
            }
            if chosen.is_none() && shade.clicked() {
                self.phone.main.create = false;
            }
        });
        match chosen {
            Some("create:playlist") => {
                self.phone.main.create = false;
                self.ask_name(tr!("New Playlist"), tr!("New Playlist"), crate::player::NameAction::NewPlaylist(vec![]));
            }
            Some(_) => {
                self.phone.main.create = false;
                self.go(Page::Moods);
            }
            None => {}
        }
    }
}

/// A heading over a part of a page.
fn section(ui: &mut Ui, pal: &Palette, title: &str) {
    ui.add_space(18.0);
    ui.label(RichText::new(title).font(look::title(20.0)).color(pal.text));
    ui.add_space(8.0);
}

/// Favourite Songs' jacket: a heart on the accent colour, lighter towards its foot.
fn liked_jacket(painter: &egui::Painter, r: Rect, pal: &Palette) {
    painter.rect_filled(r, CornerRadius::same(6), pal.accent);
    let foot = Rect::from_min_max(pos2(r.left(), r.center().y), r.max);
    painter.rect_filled(foot, CornerRadius { nw: 0, ne: 0, sw: 6, se: 6 }, Color32::from_white_alpha(40));
    painter.rect_stroke(r, CornerRadius::same(6), Stroke::NONE, egui::StrokeKind::Inside);
    icons::paint(painter, Rect::from_center_size(r.center(), r.size() * 0.42), Icon::HeartFilled, Color32::WHITE);
}
