//! APK 1.2 (issue #96, the user's ask of 2026-12-14: "We currently have a lot of free spaces in
//! search bar when idle. Add buttons like in the photo, top 2 button should be songs then audio
//! book. From there, buttons should be like moods, if clicked on redirects to moods, then genre
//! etc etc. add buttons from options available at side bar", another app's search page as a layout
//! idea only): a phone's Search with nothing typed and the box without the keyboard shows a card
//! for every page, two side by side. Songs and Audiobooks come first, then the side drawer's pages
//! in its order (`library_entries()`), each card in a colour of its own with the page's name at its
//! top left and its icon large in the bottom right corner; a tap opens the page.
//!
//! A tap on the box takes the keyboard and shows the recent searches instead (`phonerecent.rs`),
//! when there are any. The Mainstream layout's Search shows the same cards (it had only Songs and
//! Audiobooks).

use egui::{pos2, vec2, Color32, CornerRadius, Rect, Sense, Ui};
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{Page, Player};

/// A card's height, in points.
const CARD_H: f32 = 96.0;
/// Between the cards, in points.
const GAP: f32 = 12.0;
/// The Songs card's and the Audiobooks card's colours.
const SONGS: Color32 = Color32::from_rgb(0xc8, 0x32, 0x74);
const BOOKS: Color32 = Color32::from_rgb(0x3b, 0x4d, 0xb3);
/// The other cards' colours, in turn (white words read on each).
const COLOURS: [Color32; 12] = [
    Color32::from_rgb(0x0e, 0x7c, 0x66),
    Color32::from_rgb(0x84, 0x3f, 0xd0),
    Color32::from_rgb(0xb8, 0x58, 0x14),
    Color32::from_rgb(0x1f, 0x78, 0x2e),
    Color32::from_rgb(0x86, 0x58, 0x9c),
    Color32::from_rgb(0x0b, 0x6c, 0xa0),
    Color32::from_rgb(0xa8, 0x3a, 0x2e),
    Color32::from_rgb(0x5c, 0x6a, 0x14),
    Color32::from_rgb(0x9e, 0x3a, 0x88),
    Color32::from_rgb(0x2f, 0x5b, 0x88),
    Color32::from_rgb(0x7a, 0x4e, 0x2d),
    Color32::from_rgb(0x12, 0x78, 0x8a),
];

impl Player {
    /// What a phone's Search shows under its box before anything is typed: the recent searches
    /// while the box has the keyboard (when there are any), else a card for every page.
    pub(crate) fn phone_search_idle(&mut self, ui: &mut Ui, pal: &Palette) {
        self.phone.browse.clear();
        if self.phone.recent_open && self.has_recent_searches() {
            self.phone_recent_searches(ui, pal);
        } else {
            self.phone.recent.clear();
            self.phone_browse(ui);
        }
    }

    /// The cards: Songs, Audiobooks, then the side drawer's pages.
    fn phone_browse(&mut self, ui: &mut Ui) {
        let mut cards: Vec<(Icon, String, Page, Color32)> =
            vec![(Icon::Note, tr!("Songs").to_string(), Page::AllSongs, SONGS), (Icon::Book, tr!("Audiobooks").to_string(), Page::Audiobooks, BOOKS)];
        let more = self.library_entries().into_iter().filter(|e| e.page != Page::AllSongs && e.page != Page::Audiobooks);
        // (Android 1.6.0: the Song Map is Explore in the Ethical layout, as at its foot)
        let explore = self.state.layout.ethical();
        cards.extend(more.enumerate().map(|(i, e)| {
            let name = if explore && e.page == Page::SongMap { tr!("Explore").to_string() } else { e.name };
            (e.icon, name, e.page, COLOURS[i % COLOURS.len()])
        }));
        ui.add_space(14.0);
        let width = ui.available_width();
        let w = ((width - GAP) / 2.0).floor();
        let rows = cards.len().div_ceil(2) as f32;
        let (area, _) = ui.allocate_exact_size(vec2(width, rows * CARD_H + (rows - 1.0) * GAP), Sense::hover());
        let main = self.main_phone();
        let mut go = None;
        for (n, (icon, name, page, colour)) in cards.into_iter().enumerate() {
            let r = Rect::from_min_size(pos2(area.left() + (n % 2) as f32 * (w + GAP), area.top() + (n / 2) as f32 * (CARD_H + GAP)), vec2(w, CARD_H));
            let resp = ui.interact(r, ui.scope_id().with(("browse", n)), Sense::click());
            let painter = ui.painter_at(r);
            painter.rect_filled(r, CornerRadius::same(10), colour);
            // the page's icon, large and faint, running off the bottom right corner
            let side = CARD_H * 0.7;
            let at = Rect::from_center_size(pos2(r.right() - side * 0.32, r.bottom() - side * 0.3), vec2(side, side));
            icons::paint(&painter, at, icon, Color32::from_white_alpha(70));
            let g = painter.layout(name.clone(), look::title(17.0), Color32::WHITE, w - 26.0);
            painter.galley(r.left_top() + vec2(13.0, 12.0), g, Color32::WHITE);
            if resp.is_pointer_button_down_on() {
                painter.rect_filled(r, CornerRadius::same(10), Color32::from_black_alpha(50));
            }
            if main && n < 2 {
                // (the Mainstream layout's own names for its first two, which its tests use)
                self.phone.main.hits.push((format!("tile:{}", ["songs", "audiobooks"][n]), r));
            }
            self.phone.browse.push((name, r));
            if resp.clicked() {
                go = Some(page);
            }
        }
        ui.add_space(16.0);
        if let Some(page) = go {
            self.go(page);
        }
    }
}
