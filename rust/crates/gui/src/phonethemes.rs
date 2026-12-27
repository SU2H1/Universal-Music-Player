//! The Ethical and Skin Head layouts on a phone (Android 1.6.0, the user's ask of 2026-12-22:
//! "why don't you work on the APK themes … some of them are not finished"; until then both only
//! changed the colours and the font there). Their pictures of 2026-12-09 and 12-10 show the two
//! layouts on a computer, so these are those layouts fitted to a phone:
//!
//! * Ethical: the tabs Home, Explore (the Song Map), Collection (the Library page), EQ and Search
//!   (`layout::PHONE_TABS_ETHICAL`, chosen apart from the other layouts' tabs), the profile
//!   picture at the top left of them. Home (`ethical_phone_home()`) starts with a small grid of
//!   shortcuts, then rows of cards with View all. Collection (`ethical_collection()`) has the
//!   sidebar's sections as compact cards and the playlists with their covers and counts.
//! * Skin Head: no tabs at the foot but a bar at the top (`skinhead_phone_bar()`): Home, Library
//!   and EQ, then search, More (the side drawer, from the right) and the profile picture. Home
//!   (`skinhead_phone_home()`) has rows of songs three high that move sideways and rows of cards,
//!   each with See more; Library's tabs stand over its pages (`skinhead_phone_tabs()`), and
//!   Recents (`skinhead_recents()`) starts with the albums and artists played last.
//!
//! Every page stays reachable in both: Collection and the drawer hold the library's pages, the
//! sidebar's other entries, Quality Check and Settings.

use std::collections::HashMap;

use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Rect, RichText, Sense, Ui};
use realhires::{i18n, layout, tr};

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::pages::elided;
use crate::phonealbum::HeroMenu;
use crate::phonemain::liked_jacket;
use crate::player::{plural, Page, Player};
use crate::songslike::QUEUE;

/// Between cards, tiles and columns.
const GAP: f32 = 10.0;
/// A shortcut of the Ethical Home, and a card of Collection.
const TILE_H: f32 = 56.0;
/// The shortcuts of the Ethical Home: three rows of two.
const SHORTCUTS: usize = 6;
/// A card of the rows: the Ethical layout's are larger.
const CARD_ETHICAL: f32 = 164.0;
const CARD_SKINHEAD: f32 = 140.0;
/// The words under a card.
const UNDER: f32 = 46.0;
/// A song's row in Skin Head's columns, how many stand over each other, and how much of the
/// screen's width a column takes (the next one shows at the edge).
const SONG_H: f32 = 60.0;
const COLUMN: usize = 3;
const COLUMN_W: f32 = 0.86;
/// The most cards (and songs) in a row of Home and Recents.
const ROW_MOST: usize = 18;
/// A playlist's row in Collection.
const LIST_ROW: f32 = 60.0;

/// What a card, a shortcut or a row of Home stands for.
#[derive(Clone, Debug, PartialEq)]
enum Item {
    Liked,
    Mix(&'static str),
    Playlist(String),
    Album(usize),
    Artist(String),
    Song(String),
}

/// A row of Home: its name (for tests and egui), its title, where See more goes, what is in it
/// and the queue its songs play as (`songslike::QUEUE`: the one tapped, then songs like it).
struct Row<'a> {
    id: &'static str,
    title: &'a str,
    more: Option<Page>,
    items: Vec<Item>,
    queue: &'static str,
}

impl Player {
    /// Whether the page shown has the profile picture at the left of its title: the Mainstream
    /// layout's own pages and the Ethical layout's tabs (the user's words of 2026-12-10: the
    /// profile button at Ethical's top left). The other layouts have it at the right.
    pub(crate) fn phone_left_avatar(&self) -> bool {
        if self.phone.more || !self.phone_root() {
            return false;
        }
        match &self.page {
            Page::Home | Page::Search | Page::Library => self.main_phone() || self.state.layout.ethical(),
            Page::SongMap | Page::Equalizer => self.state.layout.ethical(),
            _ => false,
        }
    }

    /// The title of a phone's page, with the profile picture before it where the layout has it
    /// there (`phone_left_avatar()`).
    pub(crate) fn phone_title(&mut self, ui: &mut Ui, pal: &Palette, title: &str) {
        let text = RichText::new(title).font(look::title(28.0)).color(pal.text);
        if !self.phone_left_avatar() {
            ui.label(text);
            return;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            self.phone_avatar(ui, pal);
            ui.label(text);
        });
    }

    // ---------------------------------------------------------------- Ethical ---

    /// Home in the Ethical layout: the shortcuts, then rows of mixes, the songs played last, the
    /// albums added last and the favourites not played for long, and Your Stats.
    pub(crate) fn ethical_phone_home(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone.home.clear();
        // (☰ only while neither Collection nor More, which lead to every page, is a tab)
        let menu = !self.phone_tabs().iter().any(|k| k == "library" || k == "more");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            if menu {
                let r = icons::button(ui, Icon::Menu, 36.0, false, true, tr!("Collection"));
                self.phone.hits.push(("menu", r.rect));
                if r.clicked() {
                    self.phone.drawer = true;
                }
            }
            self.phone_avatar(ui, pal);
            ui.label(RichText::new(tr!("Home")).font(look::title(28.0)).color(pal.text));
        });
        ui.add_space(8.0);
        let mixes = self.mix_items();
        let played = self.home_items();
        let shortcuts = self.ethical_shortcuts(&mixes);
        let recent = self.added_items();
        let forgotten = self.forgotten_items();
        let year = self.year_stats();
        egui::ScrollArea::vertical().id_salt("phone-home-ethical").auto_shrink([false, false]).show(ui, |ui| {
            self.library_empty_hint(ui, pal);
            self.item_grid(ui, pal, "short", &shortcuts);
            for row in [
                Row { id: "mixes", title: tr!("Made for You"), more: Some(Page::ForYou), items: mixes, queue: "" },
                Row { id: "played", title: tr!("Recently Played"), more: Some(Page::RecentlyPlayed), items: played, queue: QUEUE },
                Row { id: "added", title: tr!("Recently Added"), more: Some(Page::Recent), items: recent, queue: "" },
                Row { id: "forgotten", title: tr!("Forgotten Favourites"), more: None, items: forgotten, queue: "Forgotten Favourites" },
            ] {
                self.card_row(ui, pal, &row, CARD_ETHICAL);
            }
            if year.logged > 0 {
                self.home_stats(ui, pal, &year);
            }
            ui.add_space(16.0);
        });
    }

    /// The Ethical Home's shortcuts: Liked Songs, the playlists played most, the Daily Mix, then
    /// the albums played last, `SHORTCUTS` of them (an even number, so the grid has no hole).
    fn ethical_shortcuts(&mut self, mixes: &[Item]) -> Vec<Item> {
        let mut out = vec![];
        if !self.state.liked.is_empty() {
            out.push(Item::Liked);
        }
        out.extend(self.main_lists().top_playlists.into_iter().take(3).map(Item::Playlist));
        out.extend(mixes.iter().find(|m| **m == Item::Mix("daily")).cloned());
        out.extend(self.played_albums().into_iter().map(Item::Album));
        out.truncate(SHORTCUTS);
        if out.len() > 1 {
            out.truncate(out.len() / 2 * 2);
        }
        out
    }

    /// Items as a grid two across: the picture at the left, the name beside it.
    fn item_grid(&mut self, ui: &mut Ui, pal: &Palette, id: &str, items: &[Item]) {
        if items.is_empty() {
            return;
        }
        let width = ui.available_width();
        let w = ((width - GAP) / 2.0).floor();
        let rows = items.len().div_ceil(2) as f32;
        let (area, _) = ui.allocate_exact_size(vec2(width, rows * (TILE_H + GAP) - GAP), Sense::hover());
        let mut open = None;
        for (n, item) in items.iter().enumerate() {
            let r = Rect::from_min_size(area.min + vec2((n % 2) as f32 * (w + GAP), (n / 2) as f32 * (TILE_H + GAP)), vec2(w, TILE_H));
            let painter = ui.painter_at(r);
            painter.rect_filled(r, CornerRadius::same(8), pal.lcd);
            let pic = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(TILE_H - 12.0, TILE_H - 12.0));
            let Some((name, _, key)) = self.item_face(&painter, pic, 5, item, pal) else { continue };
            let left = pic.right() + 10.0;
            let g = elided(ui, &name, look::title(13.5), pal.text, r.right() - left - 8.0);
            painter.galley(pos2(left, r.center().y - g.size().y / 2.0), g, pal.text);
            let resp = ui.interact(r, ui.scope_id().with((id, &key)), Sense::click());
            if resp.is_pointer_button_down_on() {
                painter.rect_filled(r, CornerRadius::same(8), Color32::from_black_alpha(50));
            }
            self.item_menu(&resp, pal, item, &name);
            self.phone.home.push((format!("{id}/{key}"), r));
            if resp.clicked() {
                open = Some(item.clone());
            }
        }
        if let Some(item) = open {
            self.open_item(&item, &[], "");
        }
    }

    /// Collection (the Library page of the Ethical layout on a phone): the sidebar's sections
    /// Music and Collection as compact cards, then the playlists with their covers and counts,
    /// New Playlist…, Quality Check, Settings and the jobs running. What is a tab at the foot is
    /// left out; everything else the sidebar or the Library page shows is here.
    pub(crate) fn ethical_collection(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone_title(ui, pal, tr!("Collection"));
        ui.add_space(4.0);
        let keys: Vec<String> = layout::shown_sidebar(&self.state.layout, &self.sidebar_available()).into_iter().filter(|k| !layout::is_heading(k)).collect();
        let tabs = self.phone_tabs();
        let foot: Vec<Page> = tabs.iter().filter_map(|k| crate::phone::phone_tab_page(k)).collect();
        let entries = self.library_entries();
        // a section's cards: (its key for the tests, icon, name, page or none for New Tab…)
        let mut sections: Vec<(&'static str, &'static str, Vec<(String, Icon, String)>)> = vec![];
        let mut pages: HashMap<String, Page> = HashMap::new();
        for (section, heading) in layout::ETHICAL_SECTIONS.iter().filter(|(s, _)| *s != "playlists") {
            let mut cards = vec![];
            for k in keys.iter().filter(|k| layout::ethical_section(k) == *section && *k != "library") {
                let page = crate::layoutwin::entry_page(k);
                if page.as_ref().is_some_and(|p| foot.contains(p)) {
                    continue;
                }
                let name = if k.starts_with(layout::TAB_PREFIX) { self.entry_label(k) } else { i18n::tr(layout::ethical_name(k)).to_string() };
                if let Some(p) = page {
                    pages.insert(k.clone(), p);
                }
                cards.push((k.clone(), crate::layoutwin::entry_icon(k), name));
            }
            sections.push((section, heading, cards));
        }
        // the Library page's entries that the sidebar has not
        for (i, e) in entries.into_iter().enumerate() {
            if foot.contains(&e.page) || pages.values().any(|p| *p == e.page) {
                continue;
            }
            let key = format!("entry:{i}");
            pages.insert(key.clone(), e.page);
            if let Some((_, _, cards)) = sections.last_mut() {
                // (New Tab… stays last)
                let at = cards.iter().position(|(k, ..)| k == "new_tab").unwrap_or(cards.len());
                cards.insert(at, (key, e.icon, e.name));
            }
        }
        self.phone.home.clear();
        self.layout_ui.sidebar_rows.clear();
        self.tab_hits.sidebar.clear();
        let mut open: Option<String> = None;
        egui::ScrollArea::vertical().id_salt("phone-collection").auto_shrink([false, false]).show(ui, |ui| {
            self.library_empty_hint(ui, pal);
            let width = ui.available_width();
            let w = ((width - GAP) / 2.0).floor();
            for (section, heading, cards) in &sections {
                if cards.is_empty() {
                    continue;
                }
                heading_line(ui, pal, i18n::tr(heading));
                let rows = cards.len().div_ceil(2) as f32;
                let (area, _) = ui.allocate_exact_size(vec2(width, rows * (TILE_H + GAP) - GAP), Sense::hover());
                for (n, (key, icon, name)) in cards.iter().enumerate() {
                    let r = Rect::from_min_size(area.min + vec2((n % 2) as f32 * (w + GAP), (n / 2) as f32 * (TILE_H + GAP)), vec2(w, TILE_H));
                    let resp = ui.interact(r, ui.scope_id().with(("collection", *section, key)), Sense::click());
                    let fill = if resp.is_pointer_button_down_on() { pal.row_hover } else { pal.lcd };
                    ui.painter().rect_filled(r, CornerRadius::same(8), fill);
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 26.0, r.center().y), vec2(22.0, 22.0)), *icon, pal.accent);
                    let g = elided(ui, name, look::title(14.0), pal.text, w - 58.0);
                    ui.painter().galley(pos2(r.left() + 48.0, r.center().y - g.size().y / 2.0), g, pal.text);
                    if let Some(tab) = key.strip_prefix(layout::TAB_PREFIX) {
                        // a tab of the user's own: its menu when held, as in the side drawer
                        crate::popmenu::menu(&resp, true, |ui| self.tab_menu(ui, tab));
                    }
                    self.phone.home.push((format!("collection:{key}"), r));
                    if resp.clicked() {
                        open = Some(key.clone());
                    }
                }
            }
            // the playlists, each with its cover and its number of songs
            heading_line(ui, pal, tr!("Playlists"));
            let lists: Vec<String> = keys.iter().filter_map(|k| k.strip_prefix(layout::PLAYLIST_PREFIX)).map(str::to_string).collect();
            for id in lists {
                self.collection_playlist(ui, pal, id);
            }
            let mut rest: Vec<String> = keys.iter().filter(|k| *k == "new_playlist").cloned().collect();
            rest.extend(layout::shown_foot(&self.state.layout).into_iter().map(str::to_string));
            for (i, key) in rest.iter().enumerate() {
                if i > 0 && rest[i - 1] == "new_playlist" {
                    ui.add_space(14.0);
                }
                let label = self.entry_label(key);
                self.sidebar_entry(ui, pal, key, &label);
            }
            ui.add_space(12.0);
            self.jobs_area(ui, pal);
        });
        if let Some(key) = open {
            match pages.remove(&key) {
                Some(page) => self.go(page),
                None => self.open_entry(&key),
            }
        }
    }

    /// A playlist's row in Collection.
    fn collection_playlist(&mut self, ui: &mut Ui, pal: &Palette, id: String) {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), LIST_ROW), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let painter = ui.painter_at(rect);
        if resp.is_pointer_button_down_on() {
            painter.rect_filled(rect, CornerRadius::same(8), pal.row_hover);
        }
        let pic = Rect::from_min_size(rect.min + vec2(0.0, 5.0), vec2(LIST_ROW - 10.0, LIST_ROW - 10.0));
        let item = Item::Playlist(id);
        let Some((name, count, key)) = self.item_face(&painter, pic, 5, &item, pal) else { return };
        words(ui, &painter, pal, pos2(pic.right() + 12.0, rect.center().y), rect.right() - pic.right() - 16.0, &name, &count, pal.text);
        self.item_menu(&resp, pal, &item, &name);
        self.phone.home.push((key, rect));
        if resp.clicked() {
            self.open_item(&item, &[], "");
        }
    }

    // -------------------------------------------------------------- Skin Head ---

    /// Skin Head's bar at the top of a phone: Home, Library (its tab shown last) and EQ, then
    /// search, More (the side drawer) and the profile picture; on a page opened from another
    /// Back first, without EQ.
    pub(crate) fn skinhead_phone_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        let root = self.phone_root();
        let full = ui.available_rect_before_wrap();
        let mut tab: Option<&'static str> = None;
        ui.allocate_ui_with_layout(full.size(), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if !root {
                let r = icons::button(ui, Icon::Back, 40.0, false, true, tr!("Back"));
                self.phone.hits.push(("back", r.rect));
                if r.clicked() {
                    self.phone_back();
                }
            }
            let mut names = vec![("home", tr!("Home"), self.page == Page::Home), ("library", tr!("Library"), self.skinhead_tab().is_some())];
            if root {
                names.push(("eq", tr!("EQ"), self.page == Page::Equalizer));
            }
            for (key, name, on) in names {
                let r = crate::skinhead::nav_word(ui, pal, name, on);
                self.phone.hits.push((key, r.rect));
                if r.clicked() {
                    tab = Some(if key == "library" { self.skinhead.tab } else { key });
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                self.phone_avatar(ui, pal);
                let r = icons::button(ui, Icon::More, 38.0, false, true, tr!("More"));
                self.phone.hits.push(("more", r.rect));
                if r.clicked() {
                    self.phone.drawer = true;
                }
                let r = icons::button(ui, Icon::Search, 38.0, self.page == Page::Search, true, tr!("Search"));
                self.phone.hits.push(("search", r.rect));
                if r.clicked() {
                    tab = Some("search");
                }
            });
        });
        if let Some(key) = tab {
            self.phone_open_tab(key);
        }
    }

    /// Library's tabs over their pages on a phone: a row a finger moves sideways. (Sort stands on
    /// the pages: beside the search icon of Albums and Artists, beside Shuffle on Songs.)
    pub(crate) fn skinhead_phone_tabs(&mut self, ui: &mut Ui, pal: &Palette, current: &'static str) {
        let mut go = None;
        let mut hits = vec![];
        // (a tab opened moves into view: with longer names they are wider than the phone)
        let seen = egui::Id::new("skinhead-phone-tab-seen");
        let new = ui.data(|d| d.get_temp::<&'static str>(seen)) != Some(current);
        ui.data_mut(|d| d.insert_temp(seen, current));
        let out = crate::phone::row(ui, egui::Id::new("skinhead-phone-tabs"), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (key, name) in layout::SKINHEAD_TABS {
                    let r = crate::skinhead::chip(ui, pal, i18n::tr(name), key == current, 22.0);
                    hits.push((format!("tab:{key}"), r.rect));
                    if new && key == current {
                        r.scroll_to_me(Some(Align::Center));
                    }
                    if r.clicked() && key != current {
                        go = Some(key);
                    }
                }
            });
        });
        self.phone.no_swipe.push(out.inner_rect);
        self.skinhead.hits.extend(hits);
        ui.add_space(10.0);
        if let Some(key) = go {
            self.phone_open_tab(key);
        }
    }

    /// The Songs tab's Sort on a phone, popping out as its other menus do.
    pub(crate) fn skinhead_song_sort(&mut self, ui: &mut Ui, pal: &Palette) {
        let (col, rev) = self.song_sort;
        let text = format!("{} {}", tr!("Sort:"), i18n::tr(col.info().1));
        let icon = if rev { Icon::ChevronDown } else { Icon::ChevronUp };
        let r = crate::pages::pill_button(ui, pal, Some(icon), &text, false, true);
        self.skinhead.hits.push(("sort".into(), r.rect));
        crate::popmenu::menu(&r, false, |ui| {
            use crate::popmenu::{caption, choice, sep};
            caption(ui, tr!("Sort by"));
            for c in crate::skinhead::SORTS {
                if choice(ui, Icon::Filter, i18n::tr(c.info().1), col == c, true) {
                    self.song_sort = (c, if col == c { rev } else { false });
                    ui.close();
                }
            }
            sep(ui);
            if choice(ui, Icon::ChevronUp, tr!("Ascending"), !rev, true) {
                self.song_sort.1 = false;
                ui.close();
            }
            if choice(ui, Icon::ChevronDown, tr!("Descending"), rev, true) {
                self.song_sort.1 = true;
                ui.close();
            }
        });
    }

    /// Home in the Skin Head layout: songs from the Daily Mix, what is on repeat, the songs
    /// played last, the mixes, the albums added last, the favourites not played for long, and
    /// Your Stats; each row with See more.
    pub(crate) fn skinhead_phone_home(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone.home.clear();
        let mixes = self.mix_items();
        let of_mix = |p: &mut Self, id: &str| -> Vec<Item> {
            let all = p.foryou_mixes();
            all.iter().find(|m| m.id == id).map(|m| m.paths.iter().take(ROW_MOST).cloned().map(Item::Song).collect()).unwrap_or_default()
        };
        let songs = of_mix(self, "daily");
        let repeat = of_mix(self, "on_repeat");
        let played = self.home_items();
        let recent = self.added_items();
        let forgotten = self.forgotten_items();
        let year = self.year_stats();
        egui::ScrollArea::vertical().id_salt("phone-home-skinhead").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(-10.0); // (the first row's heading brings its own space over it)
            self.library_empty_hint(ui, pal);
            let mix = |id: &str| Some(Page::Mix(id.to_string()));
            self.song_columns(ui, pal, &Row { id: "songs", title: tr!("Songs for You"), more: mix("daily"), items: songs, queue: "Daily Mix" });
            self.card_row(ui, pal, &Row { id: "repeat", title: tr!("On Repeat"), more: mix("on_repeat"), items: repeat, queue: "On Repeat" }, CARD_SKINHEAD);
            self.song_columns(
                ui,
                pal,
                &Row { id: "played", title: tr!("Recently Played"), more: Some(Page::RecentlyPlayed), items: played, queue: QUEUE },
            );
            self.card_row(ui, pal, &Row { id: "mixes", title: tr!("Made for You"), more: Some(Page::ForYou), items: mixes, queue: "" }, CARD_SKINHEAD);
            self.card_row(ui, pal, &Row { id: "added", title: tr!("Recently Added"), more: Some(Page::Recent), items: recent, queue: "" }, CARD_SKINHEAD);
            self.song_columns(
                ui,
                pal,
                &Row { id: "forgotten", title: tr!("Forgotten Favourites"), more: None, items: forgotten, queue: "Forgotten Favourites" },
            );
            if year.logged > 0 {
                self.home_stats(ui, pal, &year);
            }
            ui.add_space(16.0);
        });
    }

    /// The top of Recents (Library's first tab): the albums and the artists played last as cards,
    /// then the heading of the songs played last (`songs`, which follow under it) with Play and
    /// Clear history….
    pub(crate) fn skinhead_recents(&mut self, ui: &mut Ui, pal: &Palette, songs: &[String]) {
        self.phone.home.clear();
        let mut albums = self.played_albums().into_iter().map(Item::Album);
        let mut artists = self.main_lists().artists.into_iter().map(Item::Artist);
        // two albums, then an artist, as long as there are any
        let mut items = vec![];
        loop {
            let n = items.len();
            items.extend(albums.by_ref().take(2));
            items.extend(artists.next());
            if items.len() == n || n >= ROW_MOST {
                break;
            }
        }
        self.card_row(ui, pal, &Row { id: "recents", title: tr!("Albums and Artists"), more: None, items, queue: "" }, 116.0);
        heading_line(ui, pal, tr!("Song History"));
        ui.horizontal(|ui| {
            let play = crate::pages::pill(ui, pal, Icon::Play, tr!("Play"));
            self.phone.home.push(("play".into(), play.rect));
            if play.clicked() {
                self.play_in_order(songs.to_vec(), "Recently Played");
            }
            let clear = ui.button(tr!("Clear history…"));
            self.phone.home.push(("clear".into(), clear.rect));
            if clear.clicked() {
                self.confirm = Some(crate::player::ConfirmAction::ClearHistory);
            }
        });
        ui.add_space(8.0);
    }

    // ------------------------------------------------------------- both of them ---

    /// The mixes made for you that hold any song.
    fn mix_items(&mut self) -> Vec<Item> {
        self.foryou_mixes().iter().filter(|m| !m.paths.is_empty()).map(|m| Item::Mix(m.id)).collect()
    }

    /// The songs played last with what is pinned to Home first (`home_grid()`).
    fn home_items(&mut self) -> Vec<Item> {
        self.home_grid()
            .into_iter()
            .filter_map(|t| match (t.song, t.album) {
                (Some(path), _) => Some(Item::Song(path)),
                (None, album) => album.map(Item::Album),
            })
            .take(ROW_MOST)
            .collect()
    }

    fn added_items(&self) -> Vec<Item> {
        self.lib.recent.iter().take(ROW_MOST).copied().map(Item::Album).collect()
    }

    fn forgotten_items(&mut self) -> Vec<Item> {
        self.forgotten_favourites().into_iter().take(ROW_MOST).map(Item::Song).collect()
    }

    /// Paints an item's picture in `pic`; its name, the smaller words under it and its key
    /// ("album:<key>", "song:<path>"…), or None when it is gone.
    fn item_face(&mut self, painter: &egui::Painter, pic: Rect, radius: u8, item: &Item, pal: &Palette) -> Option<(String, String, String)> {
        Some(match item {
            Item::Liked => {
                liked_jacket(painter, pic, pal);
                (tr!("Liked Songs").to_string(), plural(self.state.liked.len(), "song"), "liked".into())
            }
            Item::Mix(id) => {
                let all = self.foryou_mixes();
                let mix = all.iter().find(|m| m.id == *id)?;
                let name = i18n::tr(mix.name).to_string();
                self.mosaic(painter, pic, &mix.paths, &name);
                (name, i18n::tr(mix.description).to_string(), format!("mix:{id}"))
            }
            Item::Playlist(id) => {
                let l = self.state.playlists.iter().find(|l| l.id == *id)?.clone();
                self.playlist_cover(painter, pic, &l.id, &l.songs, &l.name, radius);
                (l.name, plural(l.songs.len(), "song"), format!("playlist:{id}"))
            }
            Item::Album(a) => {
                let album = self.lib.albums.get(*a)?;
                let (key, title, artist) = (album.key.clone(), album.title.clone(), album.artist.clone());
                let tex = self.covers.get(&key, &self.lib.album_paths[*a]);
                crate::player::cover(painter, pic, tex.as_ref(), &title, radius);
                (i18n::tr_name(&title).to_string(), i18n::tr_name(&artist).to_string(), format!("album:{key}"))
            }
            Item::Artist(name) => {
                self.main_artist_picture(painter, pic, name);
                (i18n::tr_name(name).to_string(), tr!("Artist").to_string(), format!("artist:{name}"))
            }
            Item::Song(path) => {
                let t = self.lib.track(path)?.clone();
                let album = self.lib.album_index.get(&t.song().album_key()).copied();
                let tex = album.and_then(|a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]));
                crate::player::cover(painter, pic, tex.as_ref(), &t.display_album(), radius);
                (i18n::tr_name(&t.display_title()).to_string(), i18n::tr_name(&t.display_artist()).to_string(), format!("song:{path}"))
            }
        })
    }

    /// What holding an item offers: an album's, artist's or playlist's options; a song's place
    /// on Home (Pin to Home, Remove from Home).
    fn item_menu(&mut self, resp: &egui::Response, pal: &Palette, item: &Item, name: &str) {
        let menu = match item {
            Item::Album(a) => HeroMenu::Album(self.lib.albums[*a].key.clone()),
            Item::Artist(name) => HeroMenu::Group("artists", name.clone()),
            Item::Playlist(id) => HeroMenu::Playlist(id.clone()),
            Item::Song(path) => {
                if resp.long_touched() || resp.secondary_clicked() {
                    self.phone.home_menu = Some((format!("song:{path}"), name.to_string()));
                }
                return;
            }
            Item::Liked | Item::Mix(_) => return,
        };
        self.phone_card_popup(resp, pal, menu);
    }

    /// A tap on an item: its page, or for a song the songs of `items` from it as `queue` (`QUEUE`:
    /// songs like it).
    fn open_item(&mut self, item: &Item, items: &[Item], queue: &str) {
        let page = match item {
            Item::Liked => Page::Liked,
            Item::Mix(id) => Page::Mix(id.to_string()),
            Item::Playlist(id) => Page::Playlist(id.clone()),
            Item::Album(a) => Page::Album(self.lib.albums[*a].key.clone()),
            Item::Artist(name) => Page::Group("artists", name.clone()),
            Item::Song(path) => {
                if queue == QUEUE {
                    self.play_songs_like(path); // Android 1.15, as Home's 3 × 3 jackets
                } else {
                    self.play_list(songs_of(items), Some(path), queue);
                }
                return;
            }
        };
        self.go(page);
    }

    /// The heading of a row: its title, and View all (Ethical) or See more (Skin Head) at its
    /// right when it has a page; a tap anywhere on it opens that page.
    fn row_heading(&mut self, ui: &mut Ui, pal: &Palette, row: &Row) {
        ui.add_space(16.0);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
        let mut room = r.width();
        if row.more.is_some() {
            let (text, colour) = if self.state.layout.skinhead() { (tr!("See more"), pal.accent) } else { (tr!("View all"), pal.secondary) };
            let at = ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, text, look::title(13.0), colour);
            room -= at.width() + 12.0;
        }
        let g = elided(ui, row.title, look::title(20.0), pal.text, room);
        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, pal.text);
        self.phone.home.push((format!("more:{}", row.id), r));
        if resp.clicked() {
            if let Some(page) = row.more.clone() {
                self.go(page);
            }
        }
        ui.add_space(6.0);
    }

    /// A row of cards that moves sideways (nothing when it is empty).
    fn card_row(&mut self, ui: &mut Ui, pal: &Palette, row: &Row, side: f32) {
        if row.items.is_empty() {
            return;
        }
        self.row_heading(ui, pal, row);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), side + UNDER), Sense::hover());
        let step = side + GAP;
        let off = crate::phone::sideways(ui, ui.scope_id().with(("cards", row.id)), area, row.items.len() as f32 * step - GAP, None, &mut self.phone.no_swipe);
        if !ui.is_rect_visible(area) {
            return;
        }
        let painter = ui.painter_at(area);
        let mut open = None;
        for (i, item) in row.items.iter().enumerate() {
            let pic = Rect::from_min_size(pos2(area.left() + i as f32 * step - off, area.top()), vec2(side, side));
            let card = Rect::from_min_max(pic.min, pos2(pic.right(), area.bottom()));
            if !card.intersects(area) {
                continue;
            }
            let Some((name, under, key)) = self.item_face(&painter, pic, 8, item, pal) else { continue };
            // (an artist's words stand under the middle of the round picture)
            let round = matches!(item, Item::Artist(_));
            let line = |text: &str, font: egui::FontId, colour: Color32, y: f32| {
                let g = elided(ui, text, font, colour, side);
                let x = if round { pic.center().x - g.size().x / 2.0 } else { pic.left() };
                painter.galley(pos2(x, y), g, colour);
            };
            line(&name, look::title(14.0), pal.text, pic.bottom() + 6.0);
            line(&under, look::text(12.5), pal.secondary, pic.bottom() + 25.0);
            self.pin_mark(&painter, pic, &key);
            let resp = ui.interact(card.intersect(area), ui.scope_id().with(("card", row.id, i)), Sense::click());
            if resp.is_pointer_button_down_on() {
                painter.rect_filled(pic, CornerRadius::same(if round { (side / 2.0) as u8 } else { 8 }), Color32::from_black_alpha(50));
            }
            self.item_menu(&resp, pal, item, &name);
            self.phone.home.push((format!("{}/{key}", row.id), pic));
            if resp.clicked() {
                open = Some(item.clone());
            }
        }
        if let Some(item) = open {
            self.open_item(&item, &row.items, row.queue);
        }
    }

    /// Songs as rows, three over each other, in columns that move sideways one at a time: the
    /// cover, the title over the artist and ⋮ with the song's menu (nothing when it is empty).
    fn song_columns(&mut self, ui: &mut Ui, pal: &Palette, row: &Row) {
        if row.items.is_empty() {
            return;
        }
        self.row_heading(ui, pal, row);
        let width = ui.available_width();
        let columns = row.items.len().div_ceil(COLUMN);
        let w = if columns > 1 { (width * COLUMN_W).floor() } else { width };
        let step = w + GAP;
        let (area, _) = ui.allocate_exact_size(vec2(width, row.items.len().min(COLUMN) as f32 * SONG_H), Sense::hover());
        let off = crate::phone::sideways(ui, ui.scope_id().with(("columns", row.id)), area, columns as f32 * step - GAP, Some(step), &mut self.phone.no_swipe);
        if !ui.is_rect_visible(area) {
            return;
        }
        let painter = ui.painter_at(area);
        let now = self.now.as_ref().map(|n| n.path.clone());
        let songs = songs_of(&row.items);
        let mut open = None;
        for (i, item) in row.items.iter().enumerate() {
            let r = Rect::from_min_size(pos2(area.left() + (i / COLUMN) as f32 * step - off, area.top() + (i % COLUMN) as f32 * SONG_H), vec2(w, SONG_H));
            if !r.intersects(area) {
                continue;
            }
            let resp = ui.interact(r.intersect(area), ui.scope_id().with(("column-song", row.id, i)), Sense::click());
            if resp.is_pointer_button_down_on() {
                painter.rect_filled(r, CornerRadius::same(8), pal.row_hover);
            }
            let pic = Rect::from_min_size(r.min + vec2(0.0, 5.0), vec2(SONG_H - 10.0, SONG_H - 10.0));
            let Some((name, under, key)) = self.item_face(&painter, pic, 4, item, pal) else { continue };
            let more = Rect::from_center_size(pos2(r.right() - 18.0, r.center().y), vec2(36.0, 44.0));
            let mut right = r.right();
            if let Item::Song(path) = item {
                right = more.left();
                if more.intersects(area) {
                    let b = ui.interact(more.intersect(area), ui.scope_id().with(("column-more", row.id, i)), Sense::click());
                    icons::paint(&painter, Rect::from_center_size(more.center(), vec2(20.0, 20.0)), Icon::More, pal.secondary);
                    self.phone_song_popup(&b, pal, path, &songs, false);
                }
            }
            let colour = if matches!((item, &now), (Item::Song(p), Some(n)) if p == n) { pal.accent } else { pal.text };
            words(ui, &painter, pal, pos2(pic.right() + 12.0, r.center().y), right - pic.right() - 16.0, &name, &under, colour);
            self.pin_mark(&painter, pic, &key);
            self.item_menu(&resp, pal, item, &name);
            self.phone.home.push((format!("{}/{key}", row.id), r));
            if resp.clicked() {
                open = Some(item.clone());
            }
        }
        if let Some(item) = open {
            self.open_item(&item, &row.items, row.queue);
        }
    }

    /// The pin on the picture of what is pinned to Home.
    fn pin_mark(&self, painter: &egui::Painter, pic: Rect, key: &str) {
        if !self.state.is_home_pinned(key) {
            return;
        }
        let side = (pic.width() * 0.3).clamp(16.0, 22.0);
        let mark = Rect::from_min_size(pos2(pic.right() - side - 2.0, pic.top() + 2.0), vec2(side, side));
        painter.circle_filled(mark.center(), side / 2.0, Color32::from_black_alpha(150));
        icons::paint(painter, mark.shrink(side * 0.18), Icon::Pin, Color32::WHITE);
    }
}

/// The songs among `items`.
fn songs_of(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Song(p) => Some(p.clone()),
            _ => None,
        })
        .collect()
}

/// A name over smaller words, both cut to `room`, around the height of `at`.
#[allow(clippy::too_many_arguments)]
fn words(ui: &Ui, painter: &egui::Painter, pal: &Palette, at: egui::Pos2, room: f32, name: &str, under: &str, colour: Color32) {
    let g = elided(ui, name, look::title(14.5), colour, room.max(10.0));
    painter.galley(pos2(at.x, at.y - g.size().y - 0.5), g, colour);
    let g = elided(ui, under, look::text(12.5), pal.secondary, room.max(10.0));
    painter.galley(pos2(at.x, at.y + 2.5), g, pal.secondary);
}

/// A heading over a part of Collection or Recents.
fn heading_line(ui: &mut Ui, pal: &Palette, title: &str) {
    ui.add_space(16.0);
    ui.label(RichText::new(title).font(look::title(18.0)).color(pal.text));
    ui.add_space(6.0);
}
