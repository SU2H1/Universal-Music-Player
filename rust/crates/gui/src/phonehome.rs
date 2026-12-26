//! A phone's Home and profile picture (issue #13 item 9; the user's design of 2026-12-13: "Home
//! (stats, recently played which is a 3x3 jacket selection, recommendations playlist etc)",
//! "Top right should be profile picture when tapped goes to settings", "Make sure to be able to
//! switch accounts").
//!
//! Home is the first of a phone's tabs unless the user chose others (`layout::PHONE_TABS`,
//! Settings → Appearance).  It shows the songs played last as a 3 × 3 grid of jackets (a tap
//! plays them from that song; Android 1.3.0, the user's report of 2026-12-15: "Recently played
//! are all albums instead of songs"), the mixes made for you, then Your Stats of the year; ☰ beside its title
//! opens the side drawer with the Library page's entries and what only the sidebar has
//! (`phone_more_rows()`), so that no page is out of reach when Library and More are not tabs.  The profile picture stands at the top right of every
//! tab's page: a tap opens Settings, whose list starts with the profile in use and Switch
//! Profile…; holding the picture opens the profile picker at once.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::{pos2, vec2, Color32, CornerRadius, Rect, RichText, Sense, Ui};
use realhires::{i18n, tr};

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::phone::PhonePage;
use crate::pages::elided;
use crate::player::{Page, Player};

/// The gap between Home's jackets and cards.
const GAP: f32 = 10.0;

/// The jackets of Home's grid: three pages of 3 × 3 (the user's ask of 2026-12-13).
pub const HOME_GRID: usize = 27;

/// A card of Home's rows (Made for You, Forgotten Favourites), points across.
const CARD: f32 = 150.0;

/// Songs for Forgotten Favourites: played at least this often, and not in the last `FORGOTTEN_DAYS`.
const FORGOTTEN_PLAYS: usize = 3;
const FORGOTTEN_DAYS: f64 = 30.0;

/// A jacket of Home's grid: an album or a song ("album:<key>", "song:<path>").
#[derive(Clone, Debug)]
pub struct HomeTile {
    pub item: String,
    pub album: Option<usize>,
    pub song: Option<String>,
    pub title: String,
    pub pinned: bool,
}

impl Player {
    /// The profile picture at the top right of a tab's page: a tap opens Settings, holding it
    /// switches the profile (Use Profiles… while profiles are off). In the Mainstream layout (APK
    /// 1.1, the user's answer of 2026-12-14) a tap opens the side drawer instead, which holds
    /// every page and Settings.
    pub(crate) fn phone_avatar(&mut self, ui: &mut Ui, pal: &Palette) {
        let size = crate::phone::AVATAR;
        let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
        let in_use = self.profile_in_use();
        let prof = self.profiles.list.enabled.then(|| self.profiles.list.get(&in_use).cloned()).flatten();
        match &prof {
            Some(p) => {
                let painter = ui.painter().clone();
                self.paint_profile(&painter, rect.center(), size / 2.0, p, None);
            }
            None => {
                ui.painter().circle_filled(rect.center(), size / 2.0, pal.lcd);
                icons::paint(ui.painter(), rect.shrink(8.0), Icon::Profile, pal.text);
            }
        }
        self.phone.hits.push(("profile", rect));
        let resp = resp.on_hover_text(prof.as_ref().map(|p| p.name.clone()).unwrap_or_else(|| tr!("Settings").to_string()));
        if resp.long_touched() {
            self.phone_switch_profile();
        } else if resp.clicked() && self.main_phone() {
            self.phone.main.create = false;
            self.phone.drawer = true;
        } else if resp.clicked() {
            self.phone.more = false;
            self.phone.settings_tab = false;
            self.go(Page::Settings);
        }
    }

    /// Switch Profile…: the profile picker, or Settings → Profiles while profiles are off.
    pub(crate) fn phone_switch_profile(&mut self) {
        if self.profiles.list.enabled {
            self.profiles.picker = true;
        } else {
            self.open_profile_settings();
            self.phone.settings_tab = true;
        }
    }

    /// The top of a phone's Settings: the profile in use with its picture and Switch Profile…
    /// (Use Profiles… while they are off).
    pub(crate) fn phone_profile_header(&mut self, ui: &mut Ui, pal: &Palette) {
        let in_use = self.profile_in_use();
        let prof = self.profiles.list.enabled.then(|| self.profiles.list.get(&in_use).cloned()).flatten();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(12), pal.lcd);
        let center = pos2(rect.left() + 36.0, rect.center().y);
        match &prof {
            Some(p) => {
                let painter = ui.painter().clone();
                self.paint_profile(&painter, center, 22.0, p, None);
            }
            None => icons::paint(ui.painter(), Rect::from_center_size(center, vec2(30.0, 30.0)), Icon::Profile, pal.text),
        }
        let (label, name) = match &prof {
            Some(p) => (tr!("Switch Profile…"), p.name.clone()),
            None => (tr!("Use Profiles…"), tr!("Profiles are off").to_string()),
        };
        let button = Rect::from_min_max(pos2(rect.right() - 150.0, rect.top() + 14.0), pos2(rect.right() - 12.0, rect.bottom() - 14.0));
        let text_w = button.left() - center.x - 34.0;
        let g = elided(ui, &name, look::title(16.0), pal.text, text_w);
        ui.painter().galley(pos2(center.x + 30.0, rect.center().y - g.size().y / 2.0), g, pal.text);
        let r = ui.put(button, egui::Button::new(RichText::new(label).color(pal.text)).corner_radius(CornerRadius::same(18)));
        self.phone.hits.push(("switch_profile", r.rect));
        if r.clicked() {
            self.phone_switch_profile();
        }
        ui.add_space(12.0);
    }

    /// A phone's Home: ☰ (the side drawer with the library's pages) beside its title, the songs
    /// played last as 3 × 3 jackets, the mixes made for you, then Your Stats of the year (the
    /// user's word of 2026-12-13: "No banner on top for your stats, scroll down for stats under
    /// the playlist").
    pub(crate) fn phone_home(&mut self, ui: &mut Ui, pal: &Palette) {
        // Android 1.6.0: the Ethical and Skin Head layouts' own (`phonethemes.rs`)
        if self.state.layout.ethical() {
            return self.ethical_phone_home(ui, pal);
        }
        if self.state.layout.skinhead() {
            return self.skinhead_phone_home(ui, pal);
        }
        let year = self.year_stats();
        let played = self.home_grid();
        let mixes: Vec<_> = self.foryou_mixes().iter().filter(|m| !m.paths.is_empty()).cloned().collect();
        self.phone.home.clear();
        // ☰ Home
        ui.horizontal(|ui| {
            let r = icons::button(ui, Icon::Menu, 36.0, false, true, tr!("Library"));
            self.phone.hits.push(("menu", r.rect));
            if r.clicked() {
                self.phone.drawer = true;
            }
            ui.label(RichText::new(tr!("Home")).font(look::title(28.0)).color(pal.text));
        });
        egui::ScrollArea::vertical().id_salt("phone-home").auto_shrink([false, false]).show(ui, |ui| {
            self.library_empty_hint(ui, pal);
            let width = ui.available_width();
            if !played.is_empty() {
                section(ui, pal, tr!("Recently Played"));
                self.home_jackets(ui, pal, &played, width);
            }
            // the mixes made for you, a row that moves sideways
            if !mixes.is_empty() {
                section(ui, pal, tr!("Made for You"));
                let side = CARD;
                let (row, _) = ui.allocate_exact_size(vec2(width, side + 28.0), Sense::hover());
                let content = mixes.len() as f32 * (side + GAP) - GAP;
                let off = crate::phone::sideways(ui, ui.id().with("home-mixes"), row, content, None, &mut self.phone.no_swipe);
                let painter = ui.painter_at(row);
                let mut open = None;
                for (i, mix) in mixes.iter().enumerate() {
                    let r = Rect::from_min_size(pos2(row.left() + i as f32 * (side + GAP) - off, row.top()), vec2(side, side));
                    let card = r.union(Rect::from_min_size(r.left_bottom(), vec2(side, 28.0)));
                    if !card.intersects(row) {
                        continue;
                    }
                    let name = i18n::tr(mix.name);
                    self.mosaic(&painter, r, &mix.paths, name);
                    let g = elided(ui, name, look::title(14.0), pal.text, side);
                    painter.galley(pos2(r.left(), r.bottom() + 6.0), g, pal.text);
                    let resp = ui.interact(card.intersect(row), ui.id().with(("home-mix", mix.id)), Sense::click());
                    if resp.is_pointer_button_down_on() {
                        painter.rect_filled(r, CornerRadius::same(8), Color32::from_black_alpha(50));
                    }
                    self.phone.home.push((format!("mix:{}", mix.id), r));
                    if resp.clicked() {
                        open = Some(mix.id.to_string());
                    }
                }
                if let Some(id) = open {
                    self.go(Page::Mix(id));
                }
            }
            // songs loved once and not played for a long time (the user's ask of 2026-12-13)
            let forgotten = self.forgotten_favourites();
            if !forgotten.is_empty() {
                section(ui, pal, tr!("Forgotten Favourites"));
                self.home_songs_row(ui, pal, &forgotten, width);
            }
            // Your Stats of the year, under the mixes
            if year.logged > 0 {
                self.home_stats(ui, pal, &year);
            }
            ui.add_space(16.0);
        });
    }

    /// Home's Your Stats: the year's minutes, songs, artists and days with music as four tiles
    /// and its top artists; a tap opens Your Stats.
    pub(crate) fn home_stats(&mut self, ui: &mut Ui, pal: &Palette, year: &realhires::stats::Stats) {
        use realhires::stats::thousands;
        ui.add_space(18.0);
        let (head, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
        ui.painter().text(head.left_center(), egui::Align2::LEFT_CENTER, tr!("Your Stats"), look::title(20.0), pal.text);
        ui.painter().text(head.right_center(), egui::Align2::RIGHT_CENTER, "›", look::title(22.0), pal.secondary);
        self.phone.home.push(("stats".into(), head));
        let mut open = resp.clicked();
        ui.add_space(8.0);
        let width = ui.available_width();
        let tiles = [
            (tr!("Minutes"), thousands((year.seconds / 60.0).round() as i64)),
            (tr!("Songs"), thousands(year.songs as i64)),
            (tr!("Artists"), thousands(year.artists as i64)),
            (tr!("Days with music"), thousands(year.days as i64)),
        ];
        let w = ((width - GAP) / 2.0).floor();
        for pair in tiles.chunks(2) {
            let (strip, _) = ui.allocate_exact_size(vec2(width, 64.0), Sense::hover());
            for (i, (k, v)) in pair.iter().enumerate() {
                let r = Rect::from_min_size(strip.min + vec2(i as f32 * (w + GAP), 0.0), vec2(w, 64.0));
                ui.painter().rect_filled(r, CornerRadius::same(12), pal.lcd);
                let g = elided(ui, k, look::text(12.0), pal.secondary, w - 28.0);
                ui.painter().galley(r.left_top() + vec2(14.0, 10.0), g, pal.secondary);
                ui.painter().text(r.left_top() + vec2(14.0, 28.0), egui::Align2::LEFT_TOP, v, look::title(22.0), pal.text);
                open |= ui.interact(r, ui.id().with(("home-stat", i, k.to_string())), Sense::click()).clicked();
            }
            ui.add_space(GAP - ui.spacing().item_spacing.y);
        }
        if !year.top_artists.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(tr!("Top artists")).font(look::title(15.0)).color(pal.text));
            for (n, row) in year.top_artists.iter().take(3).enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
                ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, format!("{}", n + 1), look::title(14.0), pal.accent);
                let g = elided(ui, i18n::tr_name(&row.name), look::text(15.0), pal.text, width - 30.0);
                ui.painter().galley(pos2(r.left() + 24.0, r.center().y - g.size().y / 2.0), g, pal.text);
                if resp.clicked() {
                    self.go(Page::Group("artists", row.name.clone()));
                    return;
                }
            }
        }
        if open {
            self.stats_period = "This year".into();
            self.go(Page::Stats);
        }
    }

    /// The side drawer (☰ of Home): the Library page's entries, then what only the sidebar has
    /// (playlists, New Playlist…, Quality Check, Settings), over the page from the left; a tap
    /// beside it, Back or a page chosen in it closes it (the user's word of 2026-12-13: "The
    /// photo stuff should be on side bar, default hidden").
    pub(crate) fn phone_drawer(&mut self, ctx: &egui::Context, pal: &Palette) {
        if !self.phone.drawer {
            return;
        }
        let screen = ctx.content_rect();
        let width = (screen.width() * 0.82).min(330.0);
        let before = (self.page.clone(), self.phone.more);
        egui::Area::new(egui::Id::new("phone-drawer"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                // (the shade over the whole screen, the status bar's place included)
                let whole = ctx.viewport_rect();
                let shade = ui.interact(whole, ui.id().with("shade"), Sense::click());
                crate::phone::painter_in(ui, whole).rect_filled(whole, CornerRadius::ZERO, Color32::from_black_alpha(140));
                if shade.clicked() {
                    self.phone.drawer = false;
                }
                // (Android 1.6.0: from the right in the Skin Head layout, under its More)
                let right = self.state.layout.skinhead();
                let left = if right { screen.right() - width } else { screen.left() };
                let panel = Rect::from_min_size(pos2(left, screen.top()), vec2(width, screen.height()));
                let corners = if right { CornerRadius { nw: 16, sw: 16, ne: 0, se: 0 } } else { CornerRadius { nw: 0, sw: 0, ne: 16, se: 16 } };
                ui.painter().rect_filled(panel, corners, pal.sidebar);
                self.phone.hits.push(("drawer", panel));
                let inner = panel.shrink2(vec2(14.0, 16.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                    // (the panel takes the clicks that fall on it, not the shade under it)
                    ui.interact(panel, ui.id().with("panel"), Sense::click());
                    let title = if right {
                        tr!("More")
                    } else if self.state.layout.ethical() {
                        tr!("Collection")
                    } else {
                        tr!("Library")
                    };
                    ui.label(RichText::new(title).font(look::title(26.0)).color(pal.text));
                    ui.add_space(8.0);
                    let entries = self.library_entries();
                    egui::ScrollArea::vertical().id_salt("phone-drawer-list").auto_shrink([false, false]).show(ui, |ui| {
                        self.library_list(ui, pal, &entries);
                        self.phone_more_rows(ui, pal);
                        ui.add_space(12.0);
                        self.jobs_area(ui, pal);
                    });
                });
            });
        if (self.page.clone(), self.phone.more) != before {
            self.phone.drawer = false;
        }
    }
    /// Home's jackets: pages of 3 × 3 side by side, a sideways swipe turns the page, dots under
    /// them say which; a tap on a song plays the grid's songs from it (a pinned album opens),
    /// holding one opens its sheet.
    fn home_jackets(&mut self, ui: &mut Ui, pal: &Palette, played: &[HomeTile], width: f32) {
        let side = ((width - 2.0 * GAP) / 3.0).floor();
        let rows = played.len().min(9).div_ceil(3) as f32;
        let pages = played.len().div_ceil(9);
        let (area, _) = ui.allocate_exact_size(vec2(width, rows * side + (rows - 1.0) * GAP), Sense::hover());
        let page_w = width + GAP;
        let off = crate::phone::sideways(ui, ui.id().with("home-jackets"), area, pages as f32 * page_w - GAP, Some(page_w), &mut self.phone.no_swipe);
        let painter = ui.painter_at(area);
        let mut open = None;
        for (n, tile) in played.iter().enumerate() {
            let (pg, k) = (n / 9, n % 9);
            let r = Rect::from_min_size(
                pos2(area.left() + pg as f32 * page_w + (k % 3) as f32 * (side + GAP) - off, area.top() + (k / 3) as f32 * (side + GAP)),
                vec2(side, side),
            );
            if !r.intersects(area) {
                continue;
            }
            let tex = tile.album.and_then(|a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]));
            crate::player::cover(&painter, r, tex.as_ref(), &tile.title, 8);
            // its name (the song's, or the album's) at the jacket's bottom left, over a shade
            // rising from its foot (APK 1.2, the user's ask of 2026-12-14: "the name of the
            // songs should be displayed on the bottom left of each jacket"; a song's title had
            // a band of its own, an album none)
            let shade = Color32::from_black_alpha(170);
            let fade = Rect::from_min_max(pos2(r.left(), r.bottom() - (side * 0.36).max(40.0)), pos2(r.right(), r.bottom() - 8.0));
            crate::phoneplayer::gradient(&painter, fade, &[(0.0, Color32::TRANSPARENT), (1.0, shade)]);
            painter.rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - 8.0), r.max), CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 }, shade);
            let g = elided(ui, i18n::tr_name(&tile.title), look::title(14.0), Color32::WHITE, side - 16.0);
            painter.galley(pos2(r.left() + 8.0, r.bottom() - 8.0 - g.size().y), g, Color32::WHITE);
            if tile.pinned {
                let mark = Rect::from_min_size(pos2(r.right() - 26.0, r.top() + 4.0), vec2(22.0, 22.0));
                painter.circle_filled(mark.center(), 11.0, Color32::from_black_alpha(150));
                icons::paint(&painter, mark.shrink(4.0), Icon::Pin, Color32::WHITE);
            }
            let resp = ui.interact(r.intersect(area), ui.id().with(("home-played", &tile.item)), Sense::click());
            if resp.is_pointer_button_down_on() {
                painter.rect_filled(r, CornerRadius::same(8), Color32::from_black_alpha(50));
            }
            let resp = resp.on_hover_text(i18n::tr_name(&tile.title));
            self.phone.home.push((tile.item.clone(), r));
            // holding a jacket: pin it, or take it off Home
            if resp.long_touched() || resp.secondary_clicked() {
                self.phone.home_menu = Some((tile.item.clone(), tile.title.clone()));
            } else if resp.clicked() {
                open = Some(tile.clone());
            }
        }
        // the dots of the pages
        if pages > 1 {
            ui.add_space(4.0);
            let (dots, _) = ui.allocate_exact_size(vec2(width, 12.0), Sense::hover());
            let at = (off / page_w).round() as usize;
            for i in 0..pages {
                let c = pos2(dots.center().x + (i as f32 - (pages - 1) as f32 / 2.0) * 14.0, dots.center().y);
                ui.painter().circle_filled(c, 3.5, if i == at { pal.text } else { pal.separator });
            }
        }
        match open {
            Some(HomeTile { song: Some(path), .. }) => {
                let songs: Vec<String> = played.iter().filter_map(|t| t.song.clone()).collect();
                self.play_list(songs, Some(&path), "Recently Played");
            }
            Some(HomeTile { album: Some(a), .. }) => {
                let key = self.lib.albums[a].key.clone();
                self.go(Page::Album(key));
            }
            _ => {}
        }
    }

    /// A row of songs that moves sideways (Forgotten Favourites): each its jacket, title and
    /// artist; a tap plays the row from that song.
    fn home_songs_row(&mut self, ui: &mut Ui, pal: &Palette, songs: &[String], width: f32) {
        let side = CARD;
        let (row, _) = ui.allocate_exact_size(vec2(width, side + 44.0), Sense::hover());
        let content = songs.len() as f32 * (side + GAP) - GAP;
        let off = crate::phone::sideways(ui, ui.id().with("home-forgotten"), row, content, None, &mut self.phone.no_swipe);
        let painter = ui.painter_at(row);
        let mut play = None;
        for (i, path) in songs.iter().enumerate() {
            let r = Rect::from_min_size(pos2(row.left() + i as f32 * (side + GAP) - off, row.top()), vec2(side, side));
            let card = r.union(Rect::from_min_size(r.left_bottom(), vec2(side, 44.0)));
            if !card.intersects(row) {
                continue;
            }
            let Some(t) = self.lib.track(path).cloned() else { continue };
            let album = self.lib.album_index.get(&t.song().album_key()).copied();
            let tex = album.and_then(|a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a]));
            crate::player::cover(&painter, r, tex.as_ref(), &t.display_album(), 8);
            let g = elided(ui, &t.display_title(), look::title(14.0), pal.text, side);
            painter.galley(pos2(r.left(), r.bottom() + 6.0), g, pal.text);
            let g = elided(ui, &t.display_artist(), look::text(12.5), pal.secondary, side);
            painter.galley(pos2(r.left(), r.bottom() + 25.0), g, pal.secondary);
            let resp = ui.interact(card.intersect(row), ui.id().with(("home-forgotten", i)), Sense::click());
            if resp.is_pointer_button_down_on() {
                painter.rect_filled(r, CornerRadius::same(8), Color32::from_black_alpha(50));
            }
            self.phone.home.push((format!("forgotten:{path}"), r));
            if resp.clicked() {
                play = Some(path.clone());
            }
        }
        if let Some(path) = play {
            self.play_list(songs.to_vec(), Some(&path), "Forgotten Favourites");
        }
    }

    /// Forgotten Favourites: the songs played at least `FORGOTTEN_PLAYS` times and not in the
    /// last `FORGOTTEN_DAYS` days, most played first (at most 20), made again only after a play.
    pub(crate) fn forgotten_favourites(&mut self) -> Vec<String> {
        if let Some((g, v)) = &self.phone.forgotten {
            if *g == (self.history_gen, self.lib.gen) {
                return v.clone();
            }
        }
        let mut v: Vec<String> = vec![];
        if let Some(h) = &self.history {
            let now = crate::foryou::now();
            let mut by: HashMap<&str, (usize, f64)> = HashMap::new();
            let plays = h.plays(0.0, None);
            for p in &plays {
                let e = by.entry(p.path.as_str()).or_insert((0, 0.0));
                e.0 += 1;
                e.1 = e.1.max(p.started);
            }
            let mut rows: Vec<(&str, usize, f64)> = by
                .into_iter()
                .filter(|(path, (n, last))| *n >= FORGOTTEN_PLAYS && now - last > FORGOTTEN_DAYS * 86400.0 && self.lib.has(path))
                .map(|(path, (n, last))| (path, n, last))
                .collect();
            rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.total_cmp(&b.2)).then(a.0.cmp(b.0)));
            v = rows.into_iter().take(20).map(|(p, _, _)| p.to_string()).collect();
        }
        self.phone.forgotten = Some(((self.history_gen, self.lib.gen), v.clone()));
        v
    }

    /// Home's 3 × 3 grid: the albums and songs pinned to it first, in the order pinned, then the
    /// songs played last, newest first, without the ones taken off Home (until they are played
    /// again). Android 1.3.0: songs, not their albums (the user's report of 2026-12-15, "Recently
    /// played are all albums instead of songs"). Android 1.12.0: one song of each album, the one
    /// played last ("For 3x3 one song per album", 2026-12-26), and none of an album that is there
    /// already as a pin; what is pinned stays as it is.
    pub(crate) fn home_grid(&mut self) -> Vec<HomeTile> {
        let mut out: Vec<HomeTile> = vec![];
        for item in self.state.home_pins.clone() {
            if let Some(key) = item.strip_prefix("album:") {
                if let Some(&a) = self.lib.album_index.get(key) {
                    out.push(HomeTile { item: item.clone(), album: Some(a), song: None, title: self.lib.albums[a].title.clone(), pinned: true });
                }
            } else if let Some(path) = item.strip_prefix("song:") {
                if let Some(t) = self.lib.track(path) {
                    let album = self.lib.album_index.get(&t.song().album_key()).copied();
                    out.push(HomeTile { item: item.clone(), album, song: Some(path.to_string()), title: t.display_title(), pinned: true });
                }
            }
        }
        let recent = self.last_of_albums();
        // (what the pages show of the songs without an album is none)
        let named = |a: &usize| self.lib.albums[*a].tracks.first().is_some_and(|t| !t.album.trim().is_empty());
        let album_of = |path: &str| self.lib.track(path).and_then(|t| self.lib.album_index.get(&t.song().album_key()).copied());
        let there: HashSet<usize> = out.iter().filter_map(|t| t.album).filter(named).collect();
        // when an album or a song of it was taken off: another of its songs would bring the
        // jacket back at once
        let mut off: HashMap<usize, f64> = HashMap::new();
        for (item, at) in &self.state.home_removed {
            let album = match item.strip_prefix("album:") {
                Some(key) => self.lib.album_index.get(key).copied(),
                None => item.strip_prefix("song:").and_then(album_of),
            };
            if let Some(a) = album.filter(named) {
                let t = off.entry(a).or_insert(*at);
                *t = t.max(*at);
            }
        }
        for (path, last) in recent.iter() {
            if out.len() >= HOME_GRID {
                break;
            }
            let item = format!("song:{path}");
            let album = album_of(path);
            let taken_off = self.state.home_removed_at(&item).is_some_and(|t| t >= *last) || album.is_some_and(|a| off.get(&a).is_some_and(|t| t >= last));
            if taken_off || album.is_some_and(|a| there.contains(&a)) || out.iter().any(|t| t.item == item) {
                continue;
            }
            let title = self.lib.track(path).map(|t| t.display_title()).unwrap_or_default();
            out.push(HomeTile { item, album, song: Some(path.clone()), title, pinned: false });
        }
        out.truncate(HOME_GRID);
        out
    }

    /// Of each album the song played last, newest first, with when; songs without an album have
    /// nothing in common, so each of them. Made again after a play and when the library changes.
    fn last_of_albums(&mut self) -> Arc<Vec<(String, f64)>> {
        let now = (self.history_gen, self.lib.gen);
        if let Some((made, list)) = &self.phone.last_of_albums {
            if *made == now {
                return list.clone();
            }
        }
        let mut last: HashMap<String, f64> = HashMap::new();
        for play in self.history.as_ref().map(|h| h.plays(0.0, None)).unwrap_or_default() {
            let t = last.entry(play.path).or_insert(play.started);
            *t = t.max(play.started);
        }
        let mut songs: Vec<(String, f64)> = last.into_iter().filter(|(path, _)| self.lib.has(path)).collect();
        songs.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut there: HashSet<String> = HashSet::new();
        songs.retain(|(path, _)| self.lib.track(path).is_some_and(|t| t.album.trim().is_empty() || there.insert(t.song().album_key())));
        let list = Arc::new(songs);
        self.phone.last_of_albums = Some((now, list.clone()));
        list
    }

    /// Pin to Home / Unpin from Home in a song's menu (a phone's; the user's ask of 2026-12-13:
    /// "Use can add song to 3x3 if they want").
    pub(crate) fn home_pin_entry(&mut self, ui: &mut Ui, path: &str) {
        let item = format!("song:{path}");
        let on = self.state.is_home_pinned(&item);
        if ui.button(if on { tr!("Unpin from Home") } else { tr!("Pin to Home") }).clicked() {
            self.state.set_home_pinned(&item, !on);
            self.save_state();
            ui.close();
        }
    }

    /// The sheet of a jacket held on Home: Pin to Home or Unpin from Home, Remove from Home.
    pub(crate) fn home_menu(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some((item, title)) = self.phone.home_menu.clone() else { return };
        let mut open = true;
        let mut done = false;
        egui::Window::new(i18n::tr_name(&title).to_string())
            .id(egui::Id::new("phone-home-menu"))
            
            .collapsible(false)
            .phone_page(ctx, &mut open, i18n::tr_name(&title).to_string())
            .show(ctx, |ui| {
                let pinned = self.state.is_home_pinned(&item);
                let row = |ui: &mut Ui, icon: Icon, label: &str| -> bool {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
                    if resp.is_pointer_button_down_on() || resp.hovered() {
                        ui.painter().rect_filled(r, CornerRadius::same(8), pal.row_hover);
                    }
                    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 22.0, r.center().y), vec2(22.0, 22.0)), icon, pal.text);
                    ui.painter().text(pos2(r.left() + 48.0, r.center().y), egui::Align2::LEFT_CENTER, label, look::text(16.0), pal.text);
                    resp.clicked()
                };
                if row(ui, Icon::Pin, if pinned { tr!("Unpin from Home") } else { tr!("Pin to Home") }) {
                    self.state.set_home_pinned(&item, !pinned);
                    done = true;
                }
                if row(ui, Icon::Close, tr!("Remove from Home")) {
                    self.state.remove_from_home(&item, crate::foryou::now());
                    done = true;
                }
            });
        if done {
            self.save_state();
        }
        if done || !open {
            self.phone.home_menu = None;
        }
    }
}

/// A heading of Home.
fn section(ui: &mut Ui, pal: &Palette, title: &str) {
    ui.add_space(18.0);
    ui.label(RichText::new(title).font(look::title(20.0)).color(pal.text));
    ui.add_space(8.0);
}

