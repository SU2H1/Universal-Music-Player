//! APK 1.2 (issue #96, the user's ask of 2026-12-14: "When you click on search bar, should display
//! past search results, should be able to remove them if they want", another app's search page as
//! a layout idea only): a phone's search box with nothing typed shows "Recent searches" while it
//! has the keyboard (without it, the cards of `phonebrowse.rs`). First a
//! row that moves sideways of the albums, artists and songs opened from the results (each its
//! jacket, an artist's round, and its name under it), then the words searched for, each with a
//! clock and an arrow at its right.
//!
//! - a tap on a jacket opens it again (a song plays);
//! - a tap on words searches for them again; the arrow puts them into the search box to change
//!   them, with the keyboard;
//! - holding either offers Remove; Clear all beside the heading removes every one.
//!
//! They are kept in player.json (`PlayerState::recent_searches`, `recent_found`): words when the
//! search box lets go of the keyboard (Enter, a tap on a result, the back gesture), and what was
//! opened from the results (`Player::note_search_opened()`).

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, Sense, Ui};
use realhires::i18n::tr_name;
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{Page, Player};

/// A jacket of the row, in points.
const JACKET: f32 = 108.0;
const GAP: f32 = 14.0;
/// A row of words searched for, in points.
const ROW_H: f32 = 52.0;

/// What a finger asked for on the recent searches.
enum Tap {
    Open(String),
    Search(String),
    Fill(String),
    Remove(String),
    ClearAll,
}

/// One thing opened from the results, as the row shows it.
struct Found {
    item: String,
    name: String,
    /// the album whose cover it shows
    album: Option<usize>,
    round: bool,
    /// an artist's albums (its photo is shown, Android 1.3.1)
    albums: Vec<usize>,
}

impl Player {
    /// The recent searches under a phone's empty search box (nothing when there are none).
    pub(crate) fn phone_recent_searches(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone.recent.clear();
        let found: Vec<Found> = self.state.recent_found.clone().iter().filter_map(|i| self.recent_found_shown(i)).collect();
        let words = self.state.recent_searches.clone();
        if found.is_empty() && words.is_empty() {
            return;
        }
        let mut tap = None;
        ui.add_space(16.0);
        // ---- the heading, and Clear all at its right
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        ui.painter().text(head.left_center(), Align2::LEFT_CENTER, tr!("Recent searches"), look::title(17.0), pal.secondary);
        let clear_g = ui.painter().layout_no_wrap(tr!("Clear all").to_string(), look::text(14.5), pal.accent);
        let clear = Rect::from_min_size(pos2(head.right() - clear_g.size().x - 16.0, head.center().y - 18.0), vec2(clear_g.size().x + 16.0, 36.0));
        let c = ui.interact(clear, ui.scope_id().with("recent-clear"), Sense::click());
        if c.is_pointer_button_down_on() {
            ui.painter().rect_filled(clear, CornerRadius::same(18), pal.hover);
        }
        ui.painter().galley(pos2(clear.center().x - clear_g.size().x / 2.0, clear.center().y - clear_g.size().y / 2.0), clear_g, pal.accent);
        self.phone.recent.push(("clear".into(), clear));
        if c.clicked() {
            tap = Some(Tap::ClearAll);
        }
        ui.add_space(10.0);
        // ---- what was opened: a row that moves sideways
        if !found.is_empty() {
            let width = ui.available_width();
            let (row, _) = ui.allocate_exact_size(vec2(width, JACKET + 30.0), Sense::hover());
            let content = found.len() as f32 * (JACKET + GAP) - GAP;
            let off = crate::phone::sideways(ui, ui.scope_id().with("recent-found"), row, content, None, &mut self.phone.no_swipe);
            let painter = ui.painter_at(row);
            for (i, f) in found.iter().enumerate() {
                let r = Rect::from_min_size(pos2(row.left() + i as f32 * (JACKET + GAP) - off, row.top()), vec2(JACKET, JACKET));
                let card = r.union(Rect::from_min_size(r.left_bottom(), vec2(JACKET, 30.0)));
                if !card.intersects(row) {
                    continue;
                }
                let tex = if f.round { self.artist_icon("artists", &f.name, &f.albums) } else { f.album.and_then(|a| self.covers.get(&self.lib.albums[a].key, &self.lib.album_paths[a])) };
                let radius = if f.round { (JACKET / 2.0) as u8 } else { 8 };
                crate::player::cover(&painter, r, tex.as_ref(), &f.name, radius);
                let g = crate::pages::elided(ui, &f.name, look::title(13.5), pal.text, JACKET);
                let at = if f.round { pos2(r.center().x - g.size().x / 2.0, r.bottom() + 7.0) } else { pos2(r.left(), r.bottom() + 7.0) };
                painter.galley(at, g, pal.text);
                let resp = ui.interact(card.intersect(row), ui.scope_id().with(("recent-found", &f.item)), Sense::click());
                if resp.is_pointer_button_down_on() {
                    painter.rect_filled(r, CornerRadius::same(radius), Color32::from_black_alpha(50));
                }
                self.phone.recent.push((f.item.clone(), r));
                if resp.clicked() {
                    tap = Some(Tap::Open(f.item.clone()));
                }
                crate::popmenu::menu(&resp, true, |ui| {
                    if crate::popmenu::item(ui, Icon::Trash, &tr!("Remove"), true) {
                        tap = Some(Tap::Remove(f.item.clone()));
                    }
                });
            }
            ui.add_space(8.0);
        }
        // ---- the words searched for
        for w in &words {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
            let resp = ui.interact(r, ui.scope_id().with(("recent-words", w)), Sense::click());
            if resp.is_pointer_button_down_on() {
                ui.painter().rect_filled(r, CornerRadius::same(8), pal.hover);
            }
            icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(24.0, 24.0)), Icon::Clock, pal.secondary);
            let fill = Rect::from_center_size(pos2(r.right() - 22.0, r.center().y), vec2(44.0, 44.0));
            let g = crate::pages::elided(ui, w, look::text(16.0), pal.text, fill.left() - r.left() - 56.0);
            ui.painter().galley(pos2(r.left() + 50.0, r.center().y - g.size().y / 2.0), g, pal.text);
            let f = ui.interact(fill, ui.scope_id().with(("recent-fill", w)), Sense::click());
            icons::paint(ui.painter(), Rect::from_center_size(fill.center(), vec2(22.0, 22.0)), Icon::FillIn, if f.is_pointer_button_down_on() { pal.text } else { pal.secondary });
            self.phone.recent.push((format!("words:{w}"), r));
            self.phone.recent.push((format!("fill:{w}"), fill));
            if f.clicked() {
                tap = Some(Tap::Fill(w.clone()));
            } else if resp.clicked() {
                tap = Some(Tap::Search(w.clone()));
            }
            crate::popmenu::menu(&resp, true, |ui| {
                if crate::popmenu::item(ui, Icon::Trash, &tr!("Remove"), true) {
                    tap = Some(Tap::Remove(w.clone()));
                }
            });
        }
        match tap {
            Some(Tap::Open(item)) => {
                self.state.note_found(&item);
                self.state_dirty = true;
                if let Some(key) = item.strip_prefix("album:") {
                    self.go(Page::Album(key.to_string()));
                } else if let Some(name) = item.strip_prefix("artist:") {
                    self.open_artist(name);
                } else if let Some(path) = item.strip_prefix("song:") {
                    self.play_list(vec![path.to_string()], Some(path), "Search");
                }
            }
            Some(Tap::Search(w)) => {
                self.state.note_search(&w);
                self.state_dirty = true;
                self.search = w;
                self.search_due = Some(std::time::Instant::now());
                ui.memory_mut(|m| m.surrender_focus(egui::Id::new("player-search")));
            }
            Some(Tap::Fill(w)) => {
                self.search = w;
                self.search_due = Some(std::time::Instant::now() + std::time::Duration::from_millis(200));
                self.phone.focus_search = true;
            }
            Some(Tap::Remove(entry)) => {
                self.state.forget_recent(&entry);
                self.state_dirty = true;
                // (the menu's tap took the keyboard from the box: give it back, so the recent
                // searches stay)
                self.phone.focus_search = true;
            }
            Some(Tap::ClearAll) => {
                self.state.recent_searches.clear();
                self.state.recent_found.clear();
                self.state_dirty = true;
            }
            None => {}
        }
    }

    /// Whether there is anything to show among the recent searches.
    pub(crate) fn has_recent_searches(&self) -> bool {
        !self.state.recent_searches.is_empty() || self.state.recent_found.iter().any(|i| self.recent_found_shown(i).is_some())
    }

    /// How the row shows something opened from the results (None when the library no longer
    /// has it).
    fn recent_found_shown(&self, item: &str) -> Option<Found> {
        if let Some(key) = item.strip_prefix("album:") {
            let a = *self.lib.album_index.get(key)?;
            return Some(Found { item: item.to_string(), name: tr_name(&self.lib.albums[a].title).to_string(), album: Some(a), round: false, albums: vec![] });
        }
        if let Some(name) = item.strip_prefix("artist:") {
            let (kind, i) = ["artists", "album_artists"].iter().find_map(|k| self.lib.find_group(k, name).map(|i| (*k, i)))?;
            let g = &self.lib.groups(kind)[i];
            let album = g.tracks.iter().find_map(|t| self.lib.album_index.get(&t.song().album_key()).copied());
            let albums = self.lib.group_albums.get(kind).and_then(|v| v.get(i)).cloned().unwrap_or_default();
            return Some(Found { item: item.to_string(), name: g.name.clone(), album, round: true, albums });
        }
        let path = item.strip_prefix("song:")?;
        let t = self.lib.track(path)?;
        let album = self.lib.album_index.get(&t.song().album_key()).copied();
        Some(Found { item: item.to_string(), name: t.display_title(), album, round: false, albums: vec![] })
    }

    /// After the search page was drawn with words in its box: what it opened (an album's or an
    /// artist's page, or a song played from its list) goes first among a phone's recent
    /// searches, with the words.
    pub(crate) fn note_search_opened(&mut self, before: (Page, Option<String>)) {
        let words = self.search_query.trim().to_string();
        if words.is_empty() {
            return;
        }
        let mut found = None;
        if self.page != before.0 {
            found = match &self.page {
                Page::Album(key) => Some(format!("album:{key}")),
                Page::Group(kind, name) if *kind == "artists" || *kind == "album_artists" => Some(format!("artist:{name}")),
                _ => None,
            };
        }
        let now = self.now.as_ref().map(|n| n.path.clone());
        if now != before.1 && self.queue_name.starts_with("Search: ") {
            found = now.map(|p| format!("song:{p}"));
        }
        if let Some(f) = found {
            self.state.note_found(&f);
            self.state.note_search(&words);
            self.state_dirty = true;
        }
    }
}
