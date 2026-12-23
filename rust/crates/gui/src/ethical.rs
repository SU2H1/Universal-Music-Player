//! 2.11 (Rust app only): the Ethical layout, as the user asked on 2026-12-09 ("make theme
//! called ethical. explore should be the map. background image when in full screen should
//! be similar to jacket color"), with every function of the app still reachable.
//!
//! * The sidebar in sections (`ethical_sidebar()`): the app's name and the search box, then
//!   Music (Home, Explore = the Song Map, For You, Moods, Recently Played, Your Stats),
//!   Collection (the library's pages, Liked and Disliked Songs, the tabs) and Playlists (each
//!   with its cover and its number of songs, then New Playlist…), with Quality Check,
//!   Settings and the jobs at the foot.  Every entry the layout shows is drawn, in the
//!   layout's order within its section (`layout::ethical_section()`), so hiding and moving
//!   entries in Customize Layout… still work and nothing goes missing.
//! * Home (the Library page, `ethical_home()`): rows of For You's mixes, the albums played
//!   lately and the albums added lately, the Your Stats banner, then the library's entries
//!   under "Your Collection".
//! * The Skin Head layout (`skinhead.rs`) shows the same Home, each row with See more.
//! * The full-screen player's background in the jacket's colour (`fullscreen.rs`
//!   `full_screen_backdrop()`, `jacketcolour.rs`).

use std::collections::HashSet;

use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, Layout, Rect, RichText, Sense, Ui};
use realhires::i18n;
use realhires::{layout, tr};

use crate::look::{self, Palette};
use crate::player::{plural, Page, Player};

/// The height of a playlist's row (its cover, name and number of songs).
const PLAYLIST_ROW: f32 = 46.0;
/// The size of the covers in Home's rows.
const TILE: f32 = 150.0;

/// What the Ethical layout drew last (tests).
#[derive(Default)]
pub struct EthicalState {
    /// the sections' headings as drawn: (section, rect)
    pub headings: Vec<(&'static str, Rect)>,
    /// the part of the sidebar's list in view
    pub list: Option<Rect>,
    /// Home's tiles: ("mix:<id>" | "played:<album key>" | "recent:<album key>", rect), and
    /// (Skin Head) its rows' See more ("more:foryou" | "more:played" | "more:recent")
    pub home: Vec<(String, Rect)>,
    /// the memo of the albums played lately: (history generation, library generation, album indexes)
    played: Option<(u64, u64, Vec<usize>)>,
}

impl EthicalState {
    #[cfg(test)]
    pub fn tile(&self, key: &str) -> Option<egui::Pos2> {
        self.home.iter().find(|(k, _)| k == key).map(|(_, r)| r.center())
    }
}

impl Player {
    /// The Ethical layout's sidebar (in the sidebar panel, instead of the standard one).
    pub fn ethical_sidebar(&mut self, ui: &mut Ui, pal: &Palette) {
        let bg = ui.interact(ui.max_rect(), ui.scope_id().with("sidebar-background"), Sense::click());
        bg.context_menu(|ui| self.layout_menu_item(ui));
        // 2.28: the profile button at the top left (the user's screenshots of 2026-12-10)
        ui.horizontal(|ui| {
            self.profile_button(ui, pal, 34.0);
            ui.add_space(4.0);
            // cut to the sidebar's width: a row wider than the kept width made the panel grow
            // and shrink again in turns, every frame
            ui.add(egui::Label::new(RichText::new(realhires::APP_NAME).font(look::title(17.0)).color(pal.text)).truncate());
        });
        ui.add_space(10.0);
        let search = egui::TextEdit::singleline(&mut self.search)
            .id(egui::Id::new("player-search"))
            .hint_text(tr!("Search"))
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(8, 5));
        if ui.add(search).changed() {
            self.search_due = Some(std::time::Instant::now() + std::time::Duration::from_millis(200));
        }
        ui.add_space(6.0);
        // 2.30 (issue #13 1br): the room the foot took, so the list ends where it begins
        let height = ui.available_height() - crate::player::sidebar_foot_room(ui, "ethical");
        let shown = egui::ScrollArea::vertical().id_salt("sidebar").max_height(height.max(100.0)).auto_shrink([false, true]).show(ui, |ui| {
            self.ethical_entries_ui(ui, pal);
        });
        self.ethical.list = Some(shown.inner_rect);
        let foot = ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            self.jobs_area(ui, pal);
            self.sidebar_foot_ui(ui, pal);
        });
        crate::player::remember_sidebar_foot(ui, "ethical", foot.response.rect.height());
    }

    /// The sections and their entries.
    fn ethical_entries_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        self.tab_hits.sidebar.clear();
        self.layout_ui.sidebar_rows.clear();
        self.ethical.headings.clear();
        let keys: Vec<String> = layout::shown_sidebar(&self.state.layout, &self.sidebar_available()).into_iter().filter(|k| !layout::is_heading(k)).collect();
        for (section, heading) in layout::ETHICAL_SECTIONS {
            let mine: Vec<&String> = keys.iter().filter(|k| layout::ethical_section(k) == section).collect();
            if mine.is_empty() {
                continue;
            }
            ui.add_space(10.0);
            let r = ui.label(RichText::new(i18n::tr(heading)).font(look::title(12.0)).color(pal.secondary)).rect;
            self.ethical.headings.push((section, r));
            ui.add_space(3.0);
            for key in mine {
                if let Some(id) = key.strip_prefix(layout::PLAYLIST_PREFIX) {
                    let id = id.to_string();
                    self.ethical_playlist_row(ui, pal, key, &id);
                } else if key.starts_with(layout::TAB_PREFIX) {
                    let label = self.entry_label(key);
                    self.sidebar_entry(ui, pal, key, &label);
                } else {
                    let label = match layout::ethical_name(key) {
                        "" => self.entry_label(key), // (an add-on)
                        name => i18n::tr(name).to_string(),
                    };
                    let before = self.layout_ui.sidebar_rows.len();
                    self.sidebar_entry(ui, pal, key, &label);
                    // Explore is the Song Map: its tooltip says so
                    if key == "songmap" {
                        if let Some((_, r)) = self.layout_ui.sidebar_rows.get(before) {
                            let r = *r;
                            ui.interact(r, ui.scope_id().with("explore-tip"), Sense::hover()).on_hover_text(tr!("Song Map"));
                        }
                    }
                }
            }
        }
    }

    /// A playlist in the Playlists section: its cover, its name with its colour label, and
    /// its number of songs; a click opens it and a right click gives its menu.
    fn ethical_playlist_row(&mut self, ui: &mut Ui, pal: &Palette, key: &str, id: &str) {
        let Some(pl) = self.state.playlists.iter().find(|p| p.id == id) else { return };
        let (name, songs) = (pl.name.clone(), pl.songs.clone());
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), PLAYLIST_ROW), Sense::click());
        let selected = self.sidebar_selected(key);
        if selected {
            ui.painter().rect_filled(rect, CornerRadius::same(6), pal.selection);
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(6), pal.row_hover);
        }
        let cover = Rect::from_min_size(pos2(rect.left() + 4.0, rect.top() + 5.0), vec2(36.0, 36.0));
        let p = ui.painter().clone();
        self.playlist_cover(&p, cover, id, &songs, &name, 4);
        let left = cover.right() + 10.0;
        let room = (rect.right() - left - 6.0).max(10.0);
        let dot = self.label_of("playlist", id);
        let g = crate::pages::elided(ui, &name, look::text(13.0), pal.text, room - if dot.is_some() { crate::labels::DOT + 8.0 } else { 0.0 });
        let w = g.size().x;
        p.galley(pos2(left, rect.top() + 6.0), g, pal.text);
        if let Some(c) = dot {
            crate::labels::paint_after_text(&p, left, w, rect.top() + 14.0, c);
        }
        p.text(pos2(left, rect.top() + 25.0), Align2::LEFT_TOP, plural(songs.len(), "song"), look::text(11.5), pal.secondary);
        self.layout_ui.sidebar_rows.push((key.to_string(), rect));
        if resp.clicked() {
            self.go(Page::Playlist(id.to_string()));
        }
        resp.context_menu(|ui| {
            self.playlist_menu(ui, id);
            ui.separator();
            self.layout_menu_item(ui);
        });
    }

    /// The albums of the songs played lately, the latest first (made once per change of the
    /// history or the library).
    pub(crate) fn played_albums(&mut self) -> Vec<usize> {
        if let Some((h, l, v)) = &self.ethical.played {
            if *h == self.history_gen && *l == self.lib.gen {
                return v.clone();
            }
        }
        let mut seen = HashSet::new();
        let mut out = vec![];
        for (path, _) in self.recently_played() {
            let Some(t) = self.lib.track(&path) else { continue };
            let key = t.song().album_key();
            if let Some(i) = self.lib.album_index.get(&key) {
                if seen.insert(*i) {
                    out.push(*i);
                }
            }
            if out.len() >= 12 {
                break;
            }
        }
        self.ethical.played = Some((self.history_gen, self.lib.gen, out.clone()));
        out
    }

    /// A row of Home: its title (a link to its page when there is one) and its tiles side
    /// by side, scrolling sideways; in the Skin Head layout "See more" at its right opens
    /// that page too (`id` names it in `EthicalState::home` as "more:<id>").
    fn home_row_title(&mut self, ui: &mut Ui, pal: &Palette, id: &str, title: &str, page: Option<Page>) {
        ui.add_space(18.0);
        let mut open = false;
        ui.horizontal(|ui| {
            let r = ui.add(egui::Label::new(RichText::new(title).font(look::title(18.0)).color(pal.text)).sense(Sense::click()));
            if page.is_some() {
                open |= r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
            }
            if page.is_some() && self.state.layout.skinhead() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.0);
                    let r = ui.add(egui::Label::new(RichText::new(tr!("See more")).font(look::title(13.0)).color(pal.accent)).sense(Sense::click()));
                    self.ethical.home.push((format!("more:{id}"), r.rect));
                    open |= r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                });
            }
        });
        if let (true, Some(page)) = (open, page) {
            self.go(page);
        }
        ui.add_space(8.0);
    }

    /// Home in the Ethical layout (the Library page): rows of mixes and albums, then the
    /// library's entries.
    pub fn ethical_home(&mut self, ui: &mut Ui, pal: &Palette) {
        let year = self.year_stats();
        let entries = self.library_entries();
        self.ethical.home.clear();
        egui::ScrollArea::vertical().id_salt("library-home").auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Home")).font(look::title(28.0)).color(pal.text));
            });
            // For You's mixes
            let mixes = self.foryou_mixes();
            if !mixes.is_empty() {
                self.home_row_title(ui, pal, "foryou", tr!("For You"), Some(Page::ForYou));
                let mut open = None;
                egui::ScrollArea::horizontal().id_salt("home-mixes").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 18.0;
                        for mix in mixes.iter() {
                            let (rect, resp) = ui.allocate_exact_size(vec2(TILE, TILE + 40.0), Sense::click());
                            let crect = Rect::from_min_size(rect.min, vec2(TILE, TILE));
                            let p = ui.painter().clone();
                            let name = i18n::tr(mix.name);
                            self.mosaic(&p, crect, &mix.paths, name);
                            if resp.hovered() {
                                p.rect_filled(crect, CornerRadius::same(8), Color32::from_black_alpha(30));
                            }
                            let g = crate::pages::elided(ui, name, look::title(13.0), pal.text, TILE);
                            p.galley(pos2(rect.left(), crect.bottom() + 6.0), g, pal.text);
                            p.text(pos2(rect.left(), crect.bottom() + 24.0), Align2::LEFT_TOP, plural(mix.paths.len(), "song"), look::text(12.0), pal.secondary);
                            self.ethical.home.push((format!("mix:{}", mix.id), crect));
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                open = Some(mix.id.to_string());
                            }
                        }
                    });
                });
                if let Some(id) = open {
                    self.go(Page::Mix(id));
                }
            }
            // the albums played lately
            let played = self.played_albums();
            if !played.is_empty() {
                self.home_row_title(ui, pal, "played", tr!("Recently Played"), Some(Page::RecentlyPlayed));
                egui::ScrollArea::horizontal().id_salt("home-played").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 18.0;
                        for a in played {
                            let at = ui.next_widget_position();
                            self.album_card(ui, pal, a, TILE);
                            let key = self.lib.albums[a].key.clone();
                            self.ethical.home.push((format!("played:{key}"), Rect::from_min_size(at, vec2(TILE, TILE))));
                        }
                    });
                });
            }
            // the albums added lately
            if !self.lib.recent.is_empty() {
                self.home_row_title(ui, pal, "recent", tr!("Recently Added"), Some(Page::Recent));
                let albums: Vec<usize> = self.lib.recent.iter().take(12).copied().collect();
                egui::ScrollArea::horizontal().id_salt("home-recent").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 18.0;
                        for a in albums {
                            let at = ui.next_widget_position();
                            self.album_card(ui, pal, a, TILE);
                            let key = self.lib.albums[a].key.clone();
                            self.ethical.home.push((format!("recent:{key}"), Rect::from_min_size(at, vec2(TILE, TILE))));
                        }
                    });
                });
            }
            self.stats_banner(ui, &year);
            // every page of the library, as on the Standard Library page
            ui.add_space(22.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Your Collection")).font(look::title(18.0)).color(pal.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.layout_buttons(ui, pal));
            });
            ui.add_space(8.0);
            self.library_empty_hint(ui, pal);
            if self.library_layout() == "List" {
                self.library_list(ui, pal, &entries);
            } else {
                self.library_tiles(ui, pal, &entries);
            }
        });
    }
}
