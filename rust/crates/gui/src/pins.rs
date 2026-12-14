//! 2.10 (the user's ask of 2026-12-09: "be able to pin song, album, artist, composer etc so
//! they stay in the top"; their choice "Top of their own page"): **Pin to Top** in the menu
//! of a song, an album, an artist, an album artist, a genre, a year, a composer and a
//! playlist keeps it first on its own page (All Songs, Albums, Artists, Album Artists,
//! Genres, Years, Composers, Playlists) whatever the sort, in the order things were pinned;
//! **Unpin** puts it back.  The pins are kept in `player.json` (`PlayerState::pins`), and a
//! pinned item shows a pin (`Icon::Pin`).  Each page's order is worked out once per change
//! of the library or the pins (`pinned_order()`), never in every frame.

use std::sync::Arc;

use egui::{vec2, Color32, Painter, Pos2, Rect, Ui};
use realhires::tr;

use crate::icons::{self, Icon};
use crate::player::Player;

/// The pin kind of a grouping page's kind ("artists" → "artist").
pub fn pin_kind(group_kind: &str) -> &'static str {
    match group_kind {
        "artists" => "artist",
        "album_artists" => "album_artist",
        "genres" => "genre",
        "years" => "year",
        "composers" => "composer",
        "albums" => "album",
        "playlists" => "playlist",
        _ => "song",
    }
}

/// The pin mark on a card's cover: a pin on a round badge at the top left.
pub fn paint_card_pin(p: &Painter, cover: Rect) {
    let c = cover.left_top() + vec2(16.0, 16.0);
    p.circle_filled(c, 12.0, Color32::from_black_alpha(150));
    icons::paint(p, Rect::from_center_size(c, vec2(17.0, 17.0)), Icon::Pin, Color32::WHITE);
}

/// The size of a song row's pin, before its title.
pub const ROW_PIN: f32 = 12.0;

/// The pin mark of a row (a song, a playlist in a list), `size` pixels, centred on `c`.
pub fn paint_row_pin(p: &Painter, c: Pos2, size: f32, color: Color32) {
    icons::paint(p, Rect::from_center_size(c, vec2(size, size)), Icon::Pin, color);
}

impl Player {
    /// Whether it is pinned (`kind` one of `playerstate::PIN_KINDS`).
    pub fn is_pinned(&self, kind: &str, key: &str) -> bool {
        self.state.is_pinned(kind, key)
    }

    /// Pin it to the top of its page, or unpin it; saved at once.
    pub fn set_pinned(&mut self, kind: &str, key: &str, on: bool) {
        if self.state.set_pinned(kind, key, on) {
            self.pins_gen += 1;
            self.save_state();
        }
    }

    /// **Pin to Top** / **Unpin** in a menu.  A phone offers no Pin to Top (the user's word of
    /// 2026-12-14, "Remove pin top": Home has Pin to Home), only Unpin for what is pinned already
    /// (in data brought from a computer).
    pub fn pin_entry(&mut self, ui: &mut Ui, kind: &str, key: &str) {
        let on = self.is_pinned(kind, key);
        if !on && crate::phone::is_phone(ui.ctx()) {
            return;
        }
        let label = if on { tr!("Unpin") } else { tr!("Pin to Top") };
        if ui.button(label).clicked() {
            self.set_pinned(kind, key, !on);
            ui.close();
        }
    }

    /// The items 0..n of a page (`id`) in their order with the pinned ones of `kind` first
    /// (`key_of` gives an item's key), made again only when the library or the pins change.
    pub fn pinned_order(&mut self, id: &str, kind: &str, n: usize, key_of: impl Fn(&Player, usize) -> String) -> Arc<Vec<usize>> {
        let key = (self.lib.gen, self.pins_gen, n);
        if let Some((k, v)) = self.pin_memo.get(id) {
            if *k == key {
                return v.clone();
            }
        }
        let all: Vec<usize> = (0..n).collect();
        let v = Arc::new(self.state.pinned_first(kind, &all, |i| key_of(self, *i)));
        if self.pin_memo.len() > 32 {
            self.pin_memo.clear();
        }
        self.pin_memo.insert(id.to_string(), (key, v.clone()));
        v
    }
}
