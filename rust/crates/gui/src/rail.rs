//! 2.11 (issue #13 item 16, `docs/player-spec.md` "16."; the user's themes of 2026-12-09):
//! the Mainstream layout's icon rail, its top bar and the Library page's chips.
//!
//! * **The rail** (`layout::RAIL_WIDTH` pixels, on the sidebar's side) takes the sidebar's
//!   place: Library (the home page, which lists every page) and Folders at the top (2.28:
//!   Search moved to the top bar);
//!   a + that creates a playlist with a cover of its own (`plcover.rs`); then the pinned
//!   albums, artists and playlists and the most played ones as covers (artists round), each
//!   opening its page, with its name on hover and Pin to Top / Unpin on a right-click
//!   (`realhires::rail::rail_items()`, worked out once per change of the library, the
//!   plays, the pins or the playlists); Quality Check and Settings at its foot.  A
//!   right-click anywhere on it offers Customize Layout….
//! * **The top bar** above the page (2.28, the user's screenshots of 2026-12-10): Home (the
//!   Library page) and the search box (the sidebar's, so Ctrl/Cmd+F reaches it) in the
//!   middle, what runs in the background (`jobs.rs`) at the left, and the profile button
//!   (`profilestats.rs`) at the top right.
//! * **The Now Playing view** at the right of the page (2.28, `nowpanel.rs`).
//! * **The chips** at the top of the Library page: All (the page as before), Music (the
//!   songs that are not audiobooks), Albums, Artists, Audiobook; kept for the session.
//!
//! Every page and action stays reachable (the user's rule of 2026-12-09): the Library page
//! lists every page the sidebar has, the playlists are on Playlists, New Tab… is in the
//! Library page's tabs, and everything else is where it is in the standard layout.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::{pos2, vec2, Align, Color32, CornerRadius, Layout, Rect, RichText, Sense, Stroke, Ui};
use realhires::i18n::{self, tr_name};
use realhires::{layout, musiclib, rail, stats, tr};

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{Page, Player};

/// The size of a cover on the rail.
pub const COVER: f32 = 48.0;
/// The size of an icon button on the rail.
const ICON: f32 = 40.0;

/// One cover of the rail, ready to draw.
#[derive(Clone, Debug)]
pub struct RailItem {
    /// `rail::RAIL_KINDS`
    pub kind: String,
    /// the pin's key (an album's key, an artist's folded name, a playlist's id)
    pub key: String,
    pub pinned: bool,
    pub page: Page,
    /// its name, for the tooltip
    pub label: String,
    /// an album cover to show: (album key, its songs)
    pub cover: Option<(String, Vec<String>)>,
    /// artists are round
    pub round: bool,
}

/// The rail's and the chips' state (`Player::rail`).
pub struct RailState {
    /// the Library page's chip (`rail::CHIPS`), kept for the session
    pub chip: &'static str,
    memo: Option<((u64, u64, u64, u64), Arc<Vec<RailItem>>)>,
    /// where the rail was drawn last
    pub rect: Option<Rect>,
    /// where its entries were drawn last: "library", "folders", "new_playlist",
    /// "quality", "settings", or "kind:key" for a cover (tests)
    pub hits: Vec<(String, Rect)>,
    /// where the chips were drawn last (tests)
    pub chip_hits: Vec<(&'static str, Rect)>,
    /// the rail's Search was clicked: the top bar's box takes the keyboard
    pub focus_search: bool,
    /// 2.28: where the top bar's Home, search box and profile button were drawn last (tests)
    pub top_hits: Vec<(String, Rect)>,
}

impl Default for RailState {
    fn default() -> Self {
        RailState { chip: "all", memo: None, rect: None, hits: vec![], chip_hits: vec![], focus_search: false, top_hits: vec![] }
    }
}

impl RailState {
    #[cfg(test)]
    pub fn hit(&self, key: &str) -> Option<Rect> {
        self.hits.iter().find(|(k, _)| k == key).map(|(_, r)| *r)
    }
}

/// A square icon button of the rail, with the selection's fill.
fn rail_button(ui: &mut Ui, pal: &Palette, icon: Icon, tip: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ICON), Sense::click());
    let r = Rect::from_center_size(rect.center(), vec2(ICON, ICON));
    if selected {
        ui.painter().rect_filled(r, CornerRadius::same(10), pal.selection);
    } else if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(10), pal.row_hover);
    }
    icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(22.0, 22.0)), icon, if selected { pal.accent } else { pal.text });
    resp.on_hover_text(tip)
}

impl Player {
    /// A number that changes when a playlist is added, removed, renamed or gets other songs.
    fn playlists_signature(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for p in &self.state.playlists {
            p.id.hash(&mut h);
            p.name.hash(&mut h);
            p.songs.len().hash(&mut h);
        }
        h.finish()
    }

    /// The rail's covers, worked out again only when the library, the plays, the pins or the
    /// playlists change.
    pub fn rail_items(&mut self) -> Arc<Vec<RailItem>> {
        let key = (self.lib.gen, self.history_gen, self.pins_gen, self.playlists_signature());
        if let Some((k, v)) = &self.rail.memo {
            if *k == key {
                return v.clone();
            }
        }
        // the counted plays of each song, then of each album, artist and playlist
        let plays = self.history.as_ref().map(|h| h.plays(0.0, None)).unwrap_or_default();
        let mut song_n: HashMap<String, i64> = HashMap::new();
        for p in plays.iter().filter(|p| stats::counted(p)) {
            *song_n.entry(p.path.clone()).or_default() += 1;
        }
        let mut played: HashMap<(String, String), i64> = HashMap::new();
        for (path, n) in &song_n {
            let Some(t) = self.lib.track(path) else { continue };
            let album = t.song().album_key();
            if self.lib.album_index.contains_key(&album) {
                *played.entry(("album".into(), album)).or_default() += n;
            }
            for a in self.lib.artists_of(t) {
                let k = realhires::playerstate::pin_key("artist", &a);
                if !k.is_empty() {
                    *played.entry(("artist".into(), k)).or_default() += n;
                }
            }
        }
        for pl in &self.state.playlists {
            let n: i64 = pl.songs.iter().map(|s| song_n.get(s).copied().unwrap_or(0)).sum();
            played.insert(("playlist".into(), pl.id.clone()), n);
        }
        let played: Vec<(String, String, i64)> = played.into_iter().map(|((k, x), n)| (k, x, n)).collect();
        let items: Vec<RailItem> =
            rail::rail_items(&self.state.pins, &played).into_iter().filter_map(|(kind, key, pinned)| self.rail_item(&kind, &key, pinned)).collect();
        let items = Arc::new(items);
        self.rail.memo = Some((key, items.clone()));
        items
    }

    /// A rail cover's page, name and picture (None when it is gone from the library).
    fn rail_item(&self, kind: &str, key: &str, pinned: bool) -> Option<RailItem> {
        let (page, label, cover, round) = match kind {
            "album" => {
                let &i = self.lib.album_index.get(key)?;
                let a = &self.lib.albums[i];
                (Page::Album(key.to_string()), tr_name(&a.title).to_string(), Some((a.key.clone(), self.lib.album_paths[i].clone())), false)
            }
            "artist" | "album_artist" => {
                let group = if kind == "artist" { "artists" } else { "album_artists" };
                let i = self.lib.find_group(group, key)?;
                let name = self.lib.groups(group)[i].name.clone();
                let first = self.lib.group_albums.get(group).and_then(|v| v.get(i)).and_then(|a| a.first().copied());
                let cover = first.map(|a| (self.lib.albums[a].key.clone(), self.lib.album_paths[a].clone()));
                (Page::Group(group, name.clone()), tr_name(&name).to_string(), cover, true)
            }
            "playlist" => {
                let p = self.state.playlist(key)?;
                let first = p.songs.iter().find_map(|s| self.lib.album_of(s)).map(|a| (a.key.clone(), a.tracks.iter().take(4).map(|t| t.path.clone()).collect()));
                (Page::Playlist(key.to_string()), p.name.clone(), first, false)
            }
            _ => return None,
        };
        Some(RailItem { kind: kind.to_string(), key: key.to_string(), pinned, page, label, cover, round })
    }

    /// The icon rail (in its panel).
    pub fn rail_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let bg = ui.interact(ui.max_rect(), ui.scope_id().with("rail-background"), Sense::click());
        bg.context_menu(|ui| self.layout_menu_item(ui));
        let mut hits: Vec<(String, Rect)> = vec![];
        let library = matches!(self.page, Page::Library);
        let r = rail_button(ui, pal, Icon::Library, tr!("Library"), library);
        hits.push(("library".into(), r.rect));
        if r.clicked() {
            self.back.clear();
            self.go(Page::Library);
        }
        r.context_menu(|ui| self.layout_menu_item(ui));
        // (2.28: Search is in the top bar, beside Home)
        let r = rail_button(ui, pal, Icon::Folder, tr!("Folders"), matches!(self.page, Page::Folders(_)));
        hits.push(("folders".into(), r.rect));
        if r.clicked() {
            self.back.clear();
            self.go(Page::Folders(None));
        }
        ui.add_space(4.0);
        let sep = ui.cursor().top();
        ui.painter().line_segment([pos2(ui.max_rect().left() + 10.0, sep), pos2(ui.max_rect().right() - 10.0, sep)], Stroke::new(1.0, pal.separator));
        ui.add_space(8.0);
        // + : a playlist with a cover of its own
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), COVER), Sense::click());
        let r = Rect::from_center_size(rect.center(), vec2(COVER, COVER));
        ui.painter().rect_filled(r, CornerRadius::same(8), if resp.hovered() { pal.row_hover } else { pal.lcd });
        icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(24.0, 24.0)), Icon::Plus, pal.text);
        hits.push(("new_playlist".into(), r));
        if resp.on_hover_text(tr!("New Playlist…")).clicked() {
            self.open_playlist_cover(None);
        }
        ui.add_space(8.0);
        // the foot: Quality Check (unless the layout hides it) and Settings
        let foot = layout::shown_foot(&self.state.layout);
        let foot_h = foot.len() as f32 * (ICON + ui.spacing().item_spacing.y) + 8.0;
        let items = self.rail_items();
        let height = (ui.available_height() - foot_h).max(COVER);
        egui::ScrollArea::vertical().id_salt("rail-covers").max_height(height).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for item in items.iter() {
                let r = self.rail_cover(ui, pal, item);
                hits.push((format!("{}:{}", item.kind, item.key), r));
            }
        });
        ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
            for key in foot.iter().rev() {
                let (icon, tip) = if *key == "settings" { (Icon::Gear, tr!("Settings")) } else { (Icon::Check, tr!("Quality Check")) };
                let page = if *key == "settings" { Page::Settings } else { Page::Quality };
                let r = rail_button(ui, pal, icon, tip, self.page == page);
                hits.push((key.to_string(), r.rect));
                if r.clicked() {
                    self.go(page);
                }
                r.context_menu(|ui| self.layout_menu_item(ui));
            }
        });
        self.rail.hits = hits;
    }

    /// One cover of the rail; returns where it was drawn.
    fn rail_cover(&mut self, ui: &mut Ui, pal: &Palette, item: &RailItem) -> Rect {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), COVER), Sense::click());
        let r = Rect::from_center_size(rect.center(), vec2(COVER, COVER));
        if !ui.is_rect_visible(r) {
            return r;
        }
        let radius = if item.round { (COVER / 2.0) as u8 } else { 8 };
        let painter = ui.painter().clone();
        let own = if item.kind == "playlist" { self.playlist_own_cover(&item.key) } else { None };
        match (own, &item.cover) {
            (Some(t), _) => crate::player::cover(&painter, r, Some(&t), &item.label, radius),
            (None, Some((key, paths))) => {
                let tex = self.covers.get(key, paths);
                crate::player::cover(&painter, r, tex.as_ref(), &item.label, radius);
            }
            (None, None) => crate::player::cover(&painter, r, None, &item.label, radius),
        }
        let selected = self.page == item.page;
        if selected {
            painter.rect_stroke(r.expand(2.0), CornerRadius::same(radius.saturating_add(2)), Stroke::new(2.0, pal.accent), egui::StrokeKind::Outside);
        } else if resp.hovered() {
            painter.rect_filled(r, CornerRadius::same(radius), Color32::from_black_alpha(40));
        }
        if item.pinned {
            let c = r.right_top() + vec2(-7.0, 7.0);
            painter.circle_filled(c, 8.0, Color32::from_black_alpha(160));
            crate::pins::paint_row_pin(&painter, c, 11.0, Color32::WHITE);
        }
        let tip = if item.pinned { format!("{}\n{}", item.label, tr!("Pinned")) } else { item.label.clone() };
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
        if resp.clicked() {
            match &item.page {
                Page::Album(key) => self.open_album_card(key),
                page => self.go(page.clone()),
            }
        }
        let (kind, key) = (item.kind.clone(), item.key.clone());
        resp.context_menu(|ui| {
            self.pin_entry(ui, &kind, &key);
            ui.separator();
            self.layout_menu_item(ui);
        });
        r
    }

    /// The Mainstream layout's top bar (2.28, the user's screenshots of 2026-12-10): Home
    /// and the search box in the middle, what runs in the background at the left and the
    /// profile button at the top right.
    pub fn top_bar_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let width = ui.available_width();
        let search_w = 420.0f32.min(width * 0.42).max(150.0);
        let middle = 48.0 + search_w;
        let left = ((width - middle) / 2.0).max(0.0);
        let mut hits = vec![];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(vec2((left - 12.0).max(0.0), 40.0), Layout::bottom_up(Align::Min), |ui| self.jobs_area(ui, pal));
            let used = ui.min_rect().width();
            ui.add_space((left - used).max(0.0));
            // Home: the Library page, the home of this layout
            let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
            let home = self.page == Page::Library;
            ui.painter().circle_filled(rect.center(), 20.0, if resp.hovered() { pal.row_hover } else { pal.lcd });
            icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(22.0, 22.0)), Icon::Home, if home { pal.text } else { pal.secondary });
            hits.push(("home".to_string(), rect));
            if resp.on_hover_text(tr!("Home")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.back.clear();
                self.go(Page::Library);
            }
            ui.add_space(8.0);
            let search = egui::TextEdit::singleline(&mut self.search)
                .id(egui::Id::new("player-search"))
                .hint_text(tr!("What do you want to play?"))
                .desired_width(search_w)
                .margin(egui::Margin::symmetric(12, 8));
            let resp = ui.add(search);
            hits.push(("search".to_string(), resp.rect));
            if resp.changed() {
                self.search_due = Some(std::time::Instant::now() + std::time::Duration::from_millis(200));
            }
            if self.rail.focus_search && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                self.rail.focus_search = false;
                resp.request_focus();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = self.profile_button(ui, pal, 36.0);
                hits.push(("profile".to_string(), r.rect));
            });
        });
        self.rail.top_hits = hits;
    }

    // ---- the Library page's chips ---------------------------------------------------
    /// The chips (Mainstream): one chosen at a time.
    pub fn library_chips(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut hits = vec![];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (key, name) in rail::CHIPS {
                let text = i18n::tr(name);
                let font = look::title(13.0);
                let w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.clone(), pal.text).size().x) + 28.0;
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
                let on = self.rail.chip == key;
                let fill = if on { pal.accent } else if resp.hovered() { pal.row_hover } else { pal.lcd };
                ui.painter().rect_filled(rect, CornerRadius::same(15), fill);
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, font, if on { pal.on_accent } else { pal.text });
                hits.push((key, rect));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.rail.chip = key;
                }
            }
        });
        self.rail.chip_hits = hits;
        ui.add_space(12.0);
    }

    /// The Library page with a chip other than All (Mainstream).
    pub fn library_chip_page(&mut self, ui: &mut Ui, pal: &Palette) {
        self.library_chips(ui, pal);
        match self.rail.chip {
            "albums" => {
                let all = self.albums_in_order(); // 2.35: in the order chosen
                self.album_cards_page(ui, pal, tr!("Albums"), "albums", &all);
            }
            "artists" => self.group_grid(ui, pal, "artists"),
            chip => {
                // Music: the songs that are not audiobooks; Audiobook: the audiobooks (2.28: also
                // the songs added with Add to Audiobooks, `autolists.rs`)
                let books = chip == "audiobook";
                let (id, title) = if books { ("chip-audiobook", "Audiobook") } else { ("chip-music", "Music") };
                let sort = Some(self.song_sort);
                let all = self.cached_list(id, sort, |p| {
                    let songs: Vec<&musiclib::Track> = p
                        .lib
                        .tracks
                        .iter()
                        .filter(|t| p.is_audiobook(t) == books)
                        .collect();
                    p.sorted_songs(songs).iter().map(|t| t.path.clone()).collect()
                });
                let list = self.filter_songs(id, all.clone());
                let count = self.page_filtering().then(|| crate::pagesearch::of_count(list.len(), all.len(), "song"));
                self.search_title(ui, pal, i18n::tr(title), count);
                if list.is_empty() && !all.is_empty() {
                    self.nothing_matches(ui, pal);
                } else if list.is_empty() {
                    let hint = if books {
                        tr!("Audiobooks appear here: songs whose genre is Audiobook or Spoken Word, .m4b files, and songs you add with Add to Audiobooks in a song's menu. They stay out of All Songs, the For You mixes, Moods and shuffling the whole library.")
                    } else {
                        tr!("Your songs appear here, without the audiobooks.")
                    };
                    ui.label(RichText::new(hint).color(pal.secondary));
                } else {
                    ui.horizontal(|ui| {
                        if crate::pages::pill(ui, pal, Icon::Play, tr!("Play")).clicked() {
                            self.play_in_order(list.to_vec(), title);
                        }
                        if crate::pages::pill(ui, pal, Icon::Shuffle, tr!("Shuffle")).clicked() {
                            self.shuffle_list(list.to_vec(), title);
                        }
                    });
                    ui.add_space(10.0);
                    self.song_table(ui, pal, &list, title, true);
                }
            }
        }
    }
}
