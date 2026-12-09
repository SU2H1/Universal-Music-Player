//! 2.9 (issue #13 item 11, the user's ask of 2026-12-08): typing a genre with the genre map's
//! help, in Properties (the Genre field), in Rename… and Merge… of a genre (`mergelist.rs`)
//! and in the Song Map page's search box.  Under the field, as a search engine does, the
//! map's names for what is being typed (`genremap::GenreMap::suggest()`) and "Did you mean
//! …?" for a typo (`did_you_mean()`); a click puts the name into the field.  Nothing is
//! matched automatically: the help is only offered.  2.9.1 (the user: "allow higher case to
//! be same result as lower case"): a genre typed that the map has, in any letter case or by
//! its parts, says "on the genre map" ("Trip Hop" is the map's trip hop), here and on the
//! "New genre" row of Rename and Merge, whose "Did you mean" shows as soon as it opens.
//!
//! The setting `genre_map_only` (off by default, the user's choice: "It should be optional")
//! refuses a genre that the map does not have under exactly that name (`off_map()`); the
//! help is shown whether or not it is on.  A field of several genres (1d) gets help for the
//! genre being typed, the text after its last ';' or ',' (`typed_start()`).

use egui::{vec2, Rect, RichText, Ui};
use realhires::genremap;
use realhires::musiclib;
use realhires::tr;

use crate::look::Palette;

/// Names suggested at most.
pub const SUGGESTIONS: usize = 6;

/// Where the genre being typed starts in `field`: after its last ';' or ',' and the spaces
/// after it.
pub fn typed_start(field: &str) -> usize {
    let cut = field.rfind([';', ',']).map(|i| i + 1).unwrap_or(0);
    cut + (field[cut..].len() - field[cut..].trim_start().len())
}

/// `field` with the genre being typed replaced by `name` (a ',' or ';' before it is kept with
/// one space after it).
pub fn with_typed(field: &str, name: &str) -> String {
    let start = typed_start(field);
    let head = &field[..start];
    if head.is_empty() {
        name.to_string()
    } else if head.ends_with(char::is_whitespace) {
        format!("{head}{name}")
    } else {
        format!("{head} {name}")
    }
}

/// The genres of a genre field that the map does not have under exactly that name (nor
/// counts as one of its genres, Properties' +), in the field's order (split as the Genres
/// page splits it, 1d).
pub fn off_map(field: &str) -> Vec<String> {
    let known = musiclib::known_genres_in([field]);
    let map = genremap::map();
    musiclib::split_genres(field, &known).into_iter().filter(|g| !map.counts(g)).collect()
}

/// Why a field is refused while "Only allow genres on the genre map" is on (translated).
pub fn refusal(off: &[String]) -> String {
    match off {
        [one] => tr!(
            "“{name}” is not on the genre map. Choose a genre the map has, or turn off “Only allow genres on the genre map”.",
            name = one
        ),
        many => tr!(
            "These genres are not on the genre map: {names}. Choose genres the map has, or turn off “Only allow genres on the genre map”.",
            names = many.iter().map(|g| format!("“{g}”")).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// The help under one field: worked out only when its text (or the map) changes.
#[derive(Default)]
pub struct GenreHelp {
    /// the text and the map's generation the help was worked out for
    key: Option<(String, u64)>,
    pub suggestions: Vec<String>,
    pub did_you_mean: Option<String>,
    /// 2.9.1: the genre being typed is on the map (any letter case, its parts, Properties' +)
    pub on_map: Option<String>,
    /// the field was typed into since the help last gave a name (only then it shows)
    pub typed: bool,
    /// where the help was drawn last: it stays while the pointer is on it, so that a click
    /// on it lands although the field loses the keyboard at the click
    pub area: Option<Rect>,
    /// each name drawn last and where (the tests click them); Did you mean's is first
    pub drawn: Vec<(String, Rect)>,
}

impl GenreHelp {
    /// Works the help out again for `field` when it changed.
    pub fn refresh(&mut self, field: &str) {
        let key = (field.to_string(), genremap::generation());
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let map = genremap::map();
        let typed = &field[typed_start(field)..];
        let exact = musiclib::genre_key(typed);
        self.suggestions =
            map.suggest(typed, SUGGESTIONS + 1).into_iter().filter(|s| musiclib::genre_key(s) != exact).take(SUGGESTIONS).map(str::to_string).collect();
        self.did_you_mean = map.did_you_mean(typed).map(str::to_string);
        self.on_map = (!exact.is_empty() && map.counts(typed)).then(|| typed.trim().to_string());
        self.key = Some(key);
    }

    /// Draws the help under the field whose response is `field_resp` (true: it has the
    /// keyboard) and returns the field's new text when a name was clicked.  Shown only after
    /// typing, while the field has the keyboard (or the pointer is on the help), and when
    /// there is something to offer.  Callers draw it in a floating `egui::Area` under the
    /// field (2.9.1): drawn in the layout, it pushed the rows below down while it showed and
    /// pulled them back when the field lost the keyboard, so a click there missed.
    pub fn ui(&mut self, ui: &mut Ui, pal: &Palette, text: &str, field_resp: &egui::Response) -> Option<String> {
        if field_resp.changed() {
            self.typed = true;
        }
        self.refresh(text);
        let over = self.area.is_some_and(|r| ui.rect_contains_pointer(r));
        let show = self.typed
            && (field_resp.has_focus() || over)
            && (!self.suggestions.is_empty() || self.did_you_mean.is_some() || self.on_map.is_some());
        self.drawn.clear();
        if !show {
            self.area = None;
            return None;
        }
        let mut picked: Option<String> = None;
        let width = field_resp.rect.width();
        let inner = egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
            ui.set_width(width - 10.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            // 2.9.1: the genre typed is on the map (as "Trip Hop" is, the map's "trip hop")
            if let Some(name) = &self.on_map {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(name).strong().color(pal.text));
                    ui.label(RichText::new(tr!("on the genre map")).color(pal.secondary));
                });
            }
            if let Some(d) = self.did_you_mean.clone() {
                let r = ui
                    .horizontal(|ui| {
                        ui.label(RichText::new(tr!("Did you mean")).color(pal.secondary));
                        let link = ui.link(RichText::new(&d).strong().color(pal.accent));
                        if link.clicked() {
                            picked = Some(d.clone());
                        }
                        link.rect
                    })
                    .inner;
                self.drawn.push((d.clone(), r));
            }
            for s in self.suggestions.clone() {
                let b = egui::Button::selectable(false, s.as_str()).min_size(vec2(ui.available_width(), 0.0)).truncate();
                let r = ui.add(b);
                if r.clicked() {
                    picked = Some(s.clone());
                }
                self.drawn.push((s, r.rect));
            }
        });
        self.area = Some(inner.response.rect);
        let name = picked?;
        self.typed = false;
        self.area = None;
        let new = with_typed(text, &name);
        // the keyboard back to the field, its cursor at the end of the name taken
        field_resp.request_focus();
        let mut st = egui::TextEdit::load_state(ui.ctx(), field_resp.id).unwrap_or_default();
        let end = egui::text::CCursor::new(new.chars().count());
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
        st.store(ui.ctx(), field_resp.id);
        Some(new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_genre_being_typed_is_the_last_piece() {
        assert_eq!(typed_start("jazz"), 0);
        assert_eq!(typed_start("Rock; jaz"), 6);
        assert_eq!(typed_start("Rock,jaz"), 5);
        assert_eq!(with_typed("Rock; jaz", "jazz"), "Rock; jazz");
        assert_eq!(with_typed("Rock,jaz", "jazz"), "Rock, jazz");
        assert_eq!(with_typed("bebo", "bebop"), "bebop");
        assert_eq!(with_typed("", "jazz"), "jazz");
    }

    #[test]
    fn only_names_on_the_map_pass() {
        assert!(off_map("jazz").is_empty());
        assert!(off_map("Jazz; Bebop").is_empty());
        assert_eq!(off_map("Jazz; Qwertyuiop"), vec!["Qwertyuiop".to_string()]);
        assert_eq!(off_map("Hip-Hop"), vec!["Hip-Hop".to_string()]);
        assert!(off_map("").is_empty());
    }
}
