//! 2.11 (Rust app only): the Skin Head layout, as the user asked on 2026-12-09 ("add theme
//! called skin head. Also when making themes, make sure all functions are involved and
//! accessible. No feature should be excluded because of a certain theme").
//!
//! * No sidebar.  The top bar (`skinhead_bar()`): the app's name, Home (the Library page,
//!   drawn as rows of mixes and albums with See more, `ethical::ethical_home()`), Library
//!   (the tab chosen last) and More at the left; what runs in the background, the search box
//!   (the sidebar's, so Ctrl/Cmd+F reaches it) and the profile button (2.28,
//!   `profilestats.rs`) at the top right.  More holds every entry the sidebar would show, in the
//!   layout's order (the playlists in a submenu), then Quality Check, Settings and
//!   Customize Layout…; a right-click on the bar offers Customize Layout… too.
//! * Library's tabs (`skinhead_tabs()`, above the page): Recents (Recently Played),
//!   Playlists, Artists, Albums and Songs (`layout::SKINHEAD_TABS`), each a page the app
//!   already has; on Songs a Sort menu.
//! * Artists are round (`pages.rs` `group_card()`), and the songs of a list show their
//!   cover before the title (`pages.rs` `table()`).
//!
//! The full-screen player and the playback bar (at the bottom) are the same as in the other
//! layouts.

use egui::{pos2, vec2, Align, Align2, CornerRadius, Layout, Rect, RichText, Sense, Stroke, Ui};
use realhires::i18n;
use realhires::{layout, tr};

use crate::icons::{self, Icon};
use crate::layoutwin::entry_page;
use crate::look::{self, Palette};
use crate::player::{Page, Player, SongCol};

/// The Sort menu's choices on the Songs tab.
pub(crate) const SORTS: [SongCol; 7] = [SongCol::Title, SongCol::Artist, SongCol::Album, SongCol::Added, SongCol::Year, SongCol::Time, SongCol::Quality];

/// What the Skin Head layout keeps (`Player::skinhead`).
pub struct SkinHeadState {
    /// the Library tab shown last (`layout::SKINHEAD_TABS`), opened by Library
    pub tab: &'static str,
    /// where the top bar's parts and the tabs were drawn last: "home", "library", "more",
    /// "sort", "tab:<key>" (tests)
    pub hits: Vec<(String, Rect)>,
}

impl Default for SkinHeadState {
    fn default() -> Self {
        SkinHeadState { tab: layout::SKINHEAD_TABS[0].0, hits: vec![] }
    }
}

impl SkinHeadState {
    #[cfg(test)]
    pub fn hit(&self, key: &str) -> Option<egui::Pos2> {
        self.hits.iter().find(|(k, _)| k == key).map(|(_, r)| r.center())
    }
}

/// A word of the top bar (Home, Library), underlined in the accent colour when it is the
/// part shown.
pub(crate) fn nav_word(ui: &mut Ui, pal: &Palette, text: &str, on: bool) -> egui::Response {
    let font = look::title(15.0);
    let w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.clone(), pal.text).size().x) + 22.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    let color = if on || resp.hovered() { pal.text } else { pal.secondary };
    ui.painter().text(rect.center() - vec2(0.0, 2.0), Align2::CENTER_CENTER, text, font, color);
    if on {
        let y = rect.bottom() - 3.0;
        ui.painter().line_segment([pos2(rect.left() + 11.0, y), pos2(rect.right() - 11.0, y)], Stroke::new(2.5, pal.accent));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A chip of Library's tabs, `pad` wider than its word.
pub(crate) fn chip(ui: &mut Ui, pal: &Palette, text: &str, on: bool, pad: f32) -> egui::Response {
    let font = look::title(13.0);
    let w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.clone(), pal.text).size().x) + pad;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    let fill = if on {
        pal.accent
    } else if resp.hovered() {
        pal.row_hover
    } else {
        pal.lcd
    };
    ui.painter().rect_filled(rect, CornerRadius::same(15), fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, font, if on { pal.on_accent } else { pal.text });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

impl Player {
    /// The Library tab of the page shown (None on any other page).
    pub fn skinhead_tab(&self) -> Option<&'static str> {
        layout::SKINHEAD_TABS.iter().map(|(k, _)| *k).find(|k| entry_page(k).is_some_and(|p| p == self.page))
    }

    /// The Skin Head layout's top bar (in its panel above the page).
    pub fn skinhead_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        let bg = ui.interact(ui.max_rect(), ui.scope_id().with("topbar-background"), Sense::click());
        bg.context_menu(|ui| self.layout_menu_item(ui));
        self.skinhead.hits.retain(|(k, _)| k.starts_with("tab:") || k == "sort");
        let mut hits: Vec<(String, Rect)> = vec![];
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.label(RichText::new(realhires::APP_NAME).font(look::title(15.0)).color(pal.text));
            ui.add_space(20.0);
            let r = nav_word(ui, pal, tr!("Home"), self.page == Page::Library);
            hits.push(("home".into(), r.rect));
            if r.clicked() {
                self.back.clear();
                self.go(Page::Library);
            }
            let r = nav_word(ui, pal, tr!("Library"), self.skinhead_tab().is_some());
            hits.push(("library".into(), r.rect));
            if r.clicked() {
                if let Some(page) = entry_page(self.skinhead.tab) {
                    self.back.clear();
                    self.go(page);
                }
            }
            ui.add_space(6.0);
            // More: every other page and action
            let r = icons::button(ui, Icon::More, 30.0, false, true, tr!("More"));
            hits.push(("more".into(), r.rect));
            egui::Popup::menu(&r).show(|ui| self.skinhead_more_menu(ui, pal));
            // 2.28 (the user's screenshots of 2026-12-10): the search box and the profile
            // button at the top right, the jobs before them
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = self.profile_button(ui, pal, 34.0);
                hits.push(("profile".into(), r.rect));
                ui.add_space(8.0);
                let search = egui::TextEdit::singleline(&mut self.search)
                    .id(egui::Id::new("player-search"))
                    .hint_text(tr!("Search"))
                    .desired_width(280.0f32.min(ui.available_width() * 0.45))
                    .margin(egui::Margin::symmetric(10, 6));
                let resp = ui.add(search);
                hits.push(("search".into(), resp.rect));
                if resp.changed() {
                    self.search_due = Some(std::time::Instant::now() + std::time::Duration::from_millis(200));
                }
                ui.add_space(8.0);
                let w = 280.0f32.min(ui.available_width());
                ui.allocate_ui_with_layout(vec2(w, 40.0), Layout::bottom_up(Align::Min), |ui| self.jobs_area(ui, pal));
            });
        });
        self.skinhead.hits.extend(hits);
    }

    /// The More menu: the sidebar's entries as the layout shows them (its headings as
    /// small titles, the playlists in a submenu), Quality Check, Settings and Customize
    /// Layout….
    fn skinhead_more_menu(&mut self, ui: &mut Ui, pal: &Palette) {
        let keys = layout::shown_sidebar(&self.state.layout, &self.sidebar_available());
        let playlists: Vec<(String, String)> =
            keys.iter().filter(|k| k.starts_with(layout::PLAYLIST_PREFIX)).map(|k| (k.clone(), self.entry_label(k))).collect();
        let mut open: Option<String> = None;
        let mut listed = false;
        let mut first = true;
        for key in &keys {
            if layout::is_heading(key) {
                if !first {
                    ui.separator();
                }
                ui.label(RichText::new(i18n::tr(layout::entry_name(key))).small().color(pal.secondary));
                continue;
            }
            first = false;
            if key.starts_with(layout::PLAYLIST_PREFIX) {
                if !std::mem::replace(&mut listed, true) {
                    ui.menu_button(tr!("Your Playlists"), |ui| {
                        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                            for (k, name) in &playlists {
                                if ui.button(name).clicked() {
                                    open = Some(k.clone());
                                    ui.close();
                                }
                            }
                        });
                    });
                }
                continue;
            }
            // the Library page is Home here
            let label = if key == "library" { tr!("Home").to_string() } else { self.entry_label(key) };
            if ui.button(label).clicked() {
                open = Some(key.clone());
                ui.close();
            }
        }
        ui.separator();
        for key in layout::shown_foot(&self.state.layout) {
            if ui.button(self.entry_label(key)).clicked() {
                open = Some(key.to_string());
                ui.close();
            }
        }
        ui.separator();
        self.layout_menu_item(ui);
        if let Some(k) = open {
            self.open_entry(&k);
        }
    }

    /// Library's tabs above a tab's page (nothing on other pages), with the Sort menu on
    /// Songs.
    pub fn skinhead_tabs(&mut self, ui: &mut Ui, pal: &Palette) {
        self.skinhead.hits.retain(|(k, _)| !k.starts_with("tab:") && k != "sort");
        let Some(current) = self.skinhead_tab() else { return };
        self.skinhead.tab = current;
        // Android 1.6.0: a phone's, which move sideways (`phonethemes.rs`)
        if crate::phone::is_phone(ui.ctx()) {
            return self.skinhead_phone_tabs(ui, pal, current);
        }
        let mut hits = vec![];
        let mut go = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (key, name) in layout::SKINHEAD_TABS {
                let r = chip(ui, pal, i18n::tr(name), key == current, 28.0);
                hits.push((format!("tab:{key}"), r.rect));
                if r.clicked() && key != current {
                    go = entry_page(key);
                }
            }
            if current == "songs" {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (col, rev) = self.song_sort;
                    let text = format!("{} {}", tr!("Sort:"), i18n::tr(col.info().1));
                    let r = ui.add(egui::Button::new(RichText::new(text).color(pal.text)).corner_radius(CornerRadius::same(15)).min_size(vec2(0.0, 30.0)));
                    hits.push(("sort".into(), r.rect));
                    egui::Popup::menu(&r).show(|ui| {
                        for c in SORTS {
                            if ui.radio(col == c, i18n::tr(c.info().1)).clicked() {
                                self.song_sort = (c, if col == c { rev } else { false });
                                ui.close();
                            }
                        }
                        ui.separator();
                        let mut down = rev;
                        if ui.checkbox(&mut down, tr!("Descending")).changed() {
                            self.song_sort.1 = down;
                        }
                    });
                });
            }
        });
        self.skinhead.hits.extend(hits);
        ui.add_space(14.0);
        if let Some(page) = go {
            self.go(page);
        }
    }
}
