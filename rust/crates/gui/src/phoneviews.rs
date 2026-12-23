//! 2.48: the page of a phone songs are copied to (`phonesend.rs`), as the user asked on
//! 2026-12-23 ("improve on UI and options to display artists instead of rows of songs, albums",
//! "option to filter and also add songs only no lrc, filter all songs instead of non transferred
//! songs").
//!
//! * Four views: artists (round cards with the artist's photo), albums (cards with the cover),
//!   songs and playlists.  An artist or album opens to its songs, an artist's by album.
//! * A filter: what is not on the phone, all songs, or what is on it.  Songs on the phone have a
//!   phone in the place of the tick box: they are never copied twice.
//! * Select All, Select None and the search are about what shows.
//! * The foot has the button, what the ticks add up to, and whether lyrics files go along.

use std::sync::Arc;

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Ui};
use realhires::fix::fmt_bytes;
use realhires::i18n::tr_name;
use realhires::transfer::Inventory;
use realhires::{n_, tr};

use crate::icons::{self, Icon};
use crate::library_pages::back_link;
use crate::look::{self, Palette};
use crate::pages::{elided, pill};
use crate::phonesend::{number, shown_name, Card, PhoneView, Plan, Row, Set, Show, Shown, Totals, View, KEEP_FREE};
use crate::player::{count, cover, plural, Player};
use crate::style::segmented;

/// The smallest width of a card, the gap between cards, and the room for its two lines of text.
const CARD: f32 = 128.0;
const GAP: f32 = 18.0;
const CARD_TEXT: f32 = 42.0;
/// The heights of the rows: a song of an opened artist or album, a song of the songs' view, an
/// opened artist's album, a playlist.
const ROW: f32 = 34.0;
const SONG: f32 = 46.0;
const HEAD: f32 = 64.0;
const LIST: f32 = 56.0;

impl Player {
    /// The cover of the album of the song at `path`.
    pub(crate) fn song_cover(&mut self, path: &str) -> Option<egui::TextureHandle> {
        let key = self.lib.album_of(path)?.key.clone();
        let i = *self.lib.album_index.get(&key)?;
        self.covers.get(&key, &self.lib.album_paths[i])
    }

    /// The picture of an artist or album of the plan.
    fn set_picture(&mut self, v: &mut PhoneView, plan: &Plan, artists: bool, i: usize) -> Option<egui::TextureHandle> {
        let set = if artists { &plan.artists[i] } else { &plan.albums[i] };
        if !artists {
            return self.song_cover(&plan.songs[*set.songs.first()?].path);
        }
        if v.art.0 != self.lib.gen {
            v.art = (self.lib.gen, Default::default());
        }
        let albums = v.art.1.entry(i).or_insert_with(|| {
            let group = self.lib.find_group("artists", &set.title);
            group.and_then(|g| self.lib.group_albums.get("artists")?.get(g).cloned()).unwrap_or_default()
        });
        self.artist_icon(&set.title, albums)
    }

    /// The library beside the phone's, with tick boxes.
    pub(crate) fn phone_choice(&mut self, ui: &mut Ui, pal: &Palette, location: &str, plan: &Arc<Plan>, inv: &Inventory) {
        // (taken out while it is drawn: the covers are asked for on the way)
        let Some(mut view) = self.phones.views.remove(location) else { return };
        let v = &mut view;
        v.ticks.clear();
        let chosen = View::of(&self.state.phone_view);
        if v.view != chosen {
            v.set_view(chosen); // (kept in player.json, for every phone)
        }
        if v.open.is_some() && v.opened(plan).is_none() {
            v.close(); // (it left the library)
        }
        share(ui, pal, plan, inv);
        let again = self.phone_tools(ui, pal, v, plan);
        ui.add_space(8.0);
        // ---- what shows, above the foot
        let height = (ui.available_height() - 92.0).max(ROW * 2.0);
        let top = ui.cursor().top();
        let shown = v.shown();
        let empty = shown.cards.is_empty() && shown.songs.is_empty() && shown.lists.is_empty();
        ui.scope(|ui| {
            if v.open.is_some() {
                self.phone_opened(ui, pal, v, plan, &shown, height);
            } else if empty {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| ui.label(RichText::new(nothing(v, plan)).color(pal.secondary)));
            } else {
                match v.view {
                    View::Artists | View::Albums => self.phone_cards(ui, pal, v, plan, &shown, height),
                    View::Songs => self.phone_songs(ui, pal, v, plan, &shown, height),
                    View::Lists => self.phone_playlists(ui, pal, v, plan, &shown, height),
                }
            }
        });
        ui.add_space((top + height - ui.cursor().top()).max(0.0));
        let send = self.phone_foot(ui, pal, v, plan, inv);
        self.phones.views.insert(location.to_string(), view);
        if again {
            self.phone_compare(location, true);
        }
        if send {
            self.phone_send(location);
        }
    }

    /// The view, the search, the filter and the buttons; true: Look Again.
    fn phone_tools(&mut self, ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan) -> bool {
        ui.horizontal(|ui| {
            let labels = [tr!("Artists"), tr!("Albums"), tr!("Songs"), tr!("Playlists")];
            if let Some(i) = segmented(ui, "phone-view", &labels, v.view as usize, false) {
                v.set_view(View::ALL[i]);
                self.state.phone_view = v.view.code().into();
                self.save_state();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let hint = if v.view == View::Lists { tr!("Playlists") } else { tr!("Songs, albums, artists") };
                let search = egui::TextEdit::singleline(&mut v.query).hint_text(hint).desired_width(ui.available_width().clamp(60.0, 220.0));
                if ui.add(search).changed() {
                    v.version += 1;
                }
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                icons::paint(ui.painter(), r, Icon::Search, pal.secondary);
            });
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            // (playlists are counted by what they would gain)
            let (missing, all, there) = if v.view == View::Lists {
                let n = |f: fn(&crate::phonesend::ListRow) -> bool| plan.lists.iter().filter(|l| f(l)).count();
                (n(|l| l.gains > 0), plan.lists.len(), n(|l| l.there))
            } else {
                (plan.missing.len(), plan.songs.len(), plan.there.len())
            };
            let labels = [
                tr!("Not on the phone ({n})", n = number(missing)),
                if v.view == View::Lists { tr!("All playlists ({n})", n = number(all)) } else { tr!("All songs ({n})", n = number(all)) },
                tr!("On the phone ({n})", n = number(there)),
            ];
            let labels: Vec<&str> = labels.iter().map(|l| l.as_ref()).collect();
            if let Some(i) = segmented(ui, "phone-show", &labels, v.show as usize, false) {
                v.show = [Show::Missing, Show::All, Show::There][i];
                v.version += 1;
            }
            ui.add_space(8.0);
            if ui.button(tr!("Select All")).clicked() {
                v.pick_shown(true);
            }
            if ui.button(tr!("Select None")).clicked() {
                v.pick_shown(false);
            }
            ui.add_enabled(!v.working, egui::Button::new(if v.working { tr!("Looking…") } else { tr!("Look Again") })).clicked()
        })
        .inner
    }

    /// The artists or albums as cards.
    fn phone_cards(&mut self, ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan, shown: &Shown, height: f32) {
        let artists = v.view == View::Artists;
        let width = ui.available_width() - 6.0;
        let cols = ((width + GAP) / (CARD + GAP)).floor().max(1.0) as usize;
        let size = ((width + GAP) / cols as f32 - GAP).min(200.0);
        ui.spacing_mut().item_spacing = vec2(GAP, GAP - 4.0);
        let scroll = egui::ScrollArea::vertical().id_salt(("phone-cards", artists)).max_height(height).min_scrolled_height(height).auto_shrink([false, false]);
        scroll.show_rows(ui, size + CARD_TEXT, shown.cards.len().div_ceil(cols), |ui, range| {
            for r in range {
                ui.horizontal(|ui| {
                    for c in shown.cards.iter().skip(r * cols).take(cols) {
                        self.phone_card(ui, pal, v, plan, c, artists, size);
                    }
                });
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn phone_card(&mut self, ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan, c: &Card, round: bool, size: f32) {
        let (rect, resp) = ui.allocate_exact_size(vec2(size, size + CARD_TEXT), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let set = if round { &plan.artists[c.set] } else { &plan.albums[c.set] };
        let tex = self.set_picture(v, plan, round, c.set);
        let pic = Rect::from_min_size(rect.min, vec2(size, size));
        let radius = if round { (size / 2.0).min(255.0) as u8 } else { 8 };
        cover(ui.painter(), pic, tex.as_ref(), &set.title, radius);
        if resp.hovered() {
            ui.painter().rect_filled(pic, CornerRadius::same(radius), Color32::from_black_alpha(30));
        }
        // ---- the tick, at the upper right
        let at = if round { pic.center() + vec2(size * 0.354, -size * 0.354) } else { pic.right_top() + vec2(-19.0, 19.0) };
        let title = set_title(set);
        if c.missing.is_empty() {
            let badge = Rect::from_center_size(at, vec2(26.0, 26.0));
            on_phone(ui, pal, badge, true);
        } else {
            let hit = Rect::from_center_size(at, vec2(34.0, 34.0));
            let on = v.ticked(plan, &c.missing);
            let r = ui.interact(hit, ui.scope_id().with(("phone-tick", round, c.set)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on == Some(true), &title));
            tick_circle(ui, pal, at, on, r.hovered());
            v.ticks.push((title.clone(), hit));
            if r.clicked() {
                v.pick(plan, c.missing.iter(), on != Some(true));
            }
        }
        // ---- its names
        let x = |w: f32| if round { rect.center().x - w / 2.0 } else { rect.left() };
        let g = elided(ui, &title, look::title(13.0), pal.text, size);
        ui.painter().galley(pos2(x(g.size().x), pic.bottom() + 5.0), g, pal.text);
        let what = songs_text(c);
        let sub = if set.artist.is_empty() { what } else { format!("{} · {what}", set.artist) };
        let g = elided(ui, &sub, look::text(11.5), pal.secondary, size);
        ui.painter().galley(pos2(x(g.size().x), pic.bottom() + 23.0), g, pal.secondary);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            v.open(set);
        }
    }

    /// An opened artist (the albums with their songs) or album (its songs).
    fn phone_opened(&mut self, ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan, shown: &Shown, height: f32) {
        let artists = v.view == View::Artists;
        let Some(set) = v.opened(plan) else { return };
        let i = if artists { plan.artists.iter().position(|s| std::ptr::eq(s, set)) } else { plan.albums.iter().position(|s| std::ptr::eq(s, set)) };
        let top = ui.cursor().top();
        let mut back = false;
        ui.horizontal(|ui| {
            let tex = i.and_then(|i| self.set_picture(v, plan, artists, i));
            let (r, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
            cover(ui.painter(), r, tex.as_ref(), &set.title, if artists { 42 } else { 8 });
            ui.add_space(8.0);
            ui.vertical(|ui| {
                back = back_link(ui, pal, if artists { tr!("Artists") } else { tr!("Albums") }).clicked();
                ui.add(egui::Label::new(RichText::new(set_title(set)).font(look::title(20.0)).color(pal.text)).truncate());
                let there = set.songs.iter().filter(|i| plan.there.contains_key(&plan.songs[**i].path)).count();
                let mut parts = vec![tr!("{there} of {n} on the phone", there = number(there), n = plural(set.songs.len(), "song")).to_string()];
                if !set.artist.is_empty() {
                    parts.insert(0, set.artist.clone());
                }
                ui.add(egui::Label::new(RichText::new(parts.join(" · ")).color(pal.secondary)).truncate());
            });
        });
        ui.add_space(8.0);
        if shown.rows.is_empty() {
            ui.label(RichText::new(nothing(v, plan)).color(pal.secondary));
        }
        // ---- the rows, albums' heads higher than songs
        let by = if artists || set.artist.is_empty() { set.title.as_str() } else { set.artist.as_str() };
        let high = |r: &Row| if matches!(r, Row::Album(_)) { HEAD } else { ROW };
        let all: f32 = shown.rows.iter().map(high).sum();
        let height = (height - (ui.cursor().top() - top)).max(ROW * 2.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let scroll = egui::ScrollArea::vertical().id_salt(("phone-open", &set.title, &set.artist)).max_height(height).min_scrolled_height(height).auto_shrink([false, false]);
        scroll.show_viewport(ui, |ui, port| {
            let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), all), Sense::hover());
            let mut y = 0.0;
            for (n, row) in shown.rows.iter().enumerate() {
                let h = high(row);
                if y + h >= port.top() && y <= port.bottom() {
                    let rect = Rect::from_min_size(area.min + vec2(0.0, y), vec2(area.width() - 6.0, h));
                    match row {
                        Row::Album(c) => self.phone_album_head(ui, pal, v, plan, &shown.cards[*c], rect),
                        Row::Song(s) => self.phone_song(ui, pal, v, plan, *s, n, rect, Some(by)),
                    }
                }
                y += h;
            }
        });
        if back {
            v.close();
        }
    }

    /// An album of the opened artist: its tick box is about this artist's songs of it.
    fn phone_album_head(&mut self, ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan, c: &Card, rect: Rect) {
        let set = &plan.albums[c.set];
        let resp = ui.interact(rect, ui.scope_id().with(("phone-head", c.set)), Sense::click());
        if c.missing.is_empty() {
            on_phone(ui, pal, Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), vec2(20.0, 20.0)), false);
        } else {
            let on = v.ticked(plan, &c.missing);
            if tick(ui, rect, ("phone-album", c.set), on) || resp.clicked() {
                v.pick(plan, c.missing.iter(), on != Some(true));
            }
        }
        let tex = self.set_picture(v, plan, false, c.set);
        let pic = Rect::from_center_size(pos2(rect.left() + 62.0, rect.center().y), vec2(50.0, 50.0));
        cover(ui.painter(), pic, tex.as_ref(), &set.title, 5);
        let end = ui.painter().text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, songs_text(c), look::text(12.0), pal.secondary);
        let g = elided(ui, &set_title(set), look::title(14.0), pal.text, end.left() - pic.right() - 24.0);
        ui.painter().galley(pos2(pic.right() + 12.0, rect.center().y - g.size().y / 2.0), g, pal.text);
    }

    /// One song: with its cover, artist and album (the songs' view), or under the name `of`, with
    /// its artist when that is another.
    #[allow(clippy::too_many_arguments)]
    fn phone_song(&mut self, ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan, i: usize, n: usize, rect: Rect, of: Option<&str>) {
        let full = of.is_none();
        let t = &plan.songs[i];
        let resp = ui.interact(rect, ui.scope_id().with(("phone-row", i)), Sense::click());
        row_back(ui, pal, rect, n);
        let there = !plan.missing.contains_key(&t.path);
        if there {
            on_phone(ui, pal, Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), vec2(20.0, 20.0)), false);
        } else {
            let on = v.picked.contains(&t.path);
            if tick(ui, rect, ("phone-song", i), Some(on)) || resp.clicked() {
                v.pick(plan, std::iter::once(&i), !on);
            }
        }
        let what = if there { tr!("On the phone").to_string() } else { fmt_bytes(t.size as f64) };
        let end = ui.painter().text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, what, look::text(12.0), pal.secondary);
        let color = if there { pal.secondary } else { pal.text };
        let mut x = rect.left() + 38.0;
        if full {
            let tex = self.song_cover(&t.path);
            let pic = Rect::from_center_size(pos2(x + 18.0, rect.center().y), vec2(36.0, 36.0));
            cover(ui.painter(), pic, tex.as_ref(), &t.title, 4);
            x = pic.right() + 10.0;
        }
        let room = end.left() - x - 12.0;
        let by = [&t.artist, &t.album].into_iter().take(if full { 2 } else { 1 }).filter(|s| !s.trim().is_empty() && of != Some(s.as_str())).cloned().collect::<Vec<_>>().join(" · ");
        let g = elided(ui, &shown_name(t), look::text(13.0), color, room);
        let (w, h) = (g.size().x, g.size().y);
        if full {
            ui.painter().galley(pos2(x, rect.center().y - h - 0.5), g, color);
            let g = elided(ui, &by, look::text(11.5), pal.secondary, room);
            ui.painter().galley(pos2(x, rect.center().y + 1.5), g, pal.secondary);
            return;
        }
        ui.painter().galley(pos2(x, rect.center().y - h / 2.0), g, color);
        if room - w > 60.0 && !by.is_empty() {
            let g = elided(ui, &by, look::text(12.0), pal.secondary, room - w - 12.0);
            ui.painter().galley(pos2(x + w + 12.0, rect.center().y - g.size().y / 2.0), g, pal.secondary);
        }
    }

    fn phone_songs(&mut self, ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan, shown: &Shown, height: f32) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let scroll = egui::ScrollArea::vertical().id_salt("phone-songs").max_height(height).min_scrolled_height(height).auto_shrink([false, false]);
        scroll.show_rows(ui, SONG, shown.songs.len(), |ui, range| {
            for n in range {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, SONG), Sense::hover());
                self.phone_song(ui, pal, v, plan, shown.songs[n], n, rect, None);
            }
        });
    }

    fn phone_playlists(&mut self, ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan, shown: &Shown, height: f32) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let scroll = egui::ScrollArea::vertical().id_salt("phone-lists").max_height(height).min_scrolled_height(height).auto_shrink([false, false]);
        scroll.show_rows(ui, LIST, shown.lists.len(), |ui, range| {
            for n in range {
                let l = &plan.lists[shown.lists[n]];
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width() - 6.0, LIST), Sense::click());
                row_back(ui, pal, rect, n);
                let can = l.gains > 0;
                if !can {
                    on_phone(ui, pal, Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), vec2(20.0, 20.0)), false);
                } else if tick(ui, rect, ("phone-list", &l.id), Some(v.picked_lists.contains(&l.id))) || resp.clicked() {
                    if !v.picked_lists.remove(&l.id) {
                        v.picked_lists.insert(l.id.clone());
                    }
                    v.version += 1;
                }
                let pic = Rect::from_center_size(pos2(rect.left() + 60.0, rect.center().y), vec2(44.0, 44.0));
                self.playlist_cover(ui.painter(), pic, &l.id, &l.songs, &l.name, 5);
                let mut what = if !can {
                    tr!("On the phone").to_string()
                } else if l.there {
                    count(l.gains, n_!("On the phone, gains 1 song"), n_!("On the phone, gains {n} songs"))
                } else {
                    tr!("New on the phone, {songs}", songs = plural(l.songs.len(), "song")).to_string()
                };
                if !l.missing.is_empty() {
                    let bytes: u64 = l.missing.iter().filter_map(|p| plan.missing.get(p)).sum();
                    what = format!("{what} · {}", tr!("{size} to copy", size = fmt_bytes(bytes as f64)));
                }
                let (x, room) = (pic.right() + 12.0, rect.right() - pic.right() - 20.0);
                let color = if can { pal.text } else { pal.secondary };
                let g = elided(ui, &l.name, look::title(13.5), color, room);
                ui.painter().galley(pos2(x, rect.center().y - g.size().y - 0.5), g, color);
                let g = elided(ui, &what, look::text(12.0), pal.secondary, room);
                ui.painter().galley(pos2(x, rect.center().y + 2.0), g, pal.secondary);
            }
        });
    }

    /// The button, what goes, and whether lyrics files go along; true: Copy to Phone.
    fn phone_foot(&mut self, ui: &mut Ui, pal: &Palette, v: &mut PhoneView, plan: &Plan, inv: &Inventory) -> bool {
        let t = v.totals();
        let lyrics = if self.state.phone_songs_only { 0 } else { plan.lyrics };
        let fits = inv.free.is_none_or(|f| t.bytes == 0 || t.bytes + KEEP_FREE <= f);
        let some = t != Totals::default() || lyrics > 0;
        let busy = self.phones.running();
        let mut send = false;
        ui.separator();
        ui.horizontal(|ui| {
            let mut along = !self.state.phone_songs_only;
            let what = ui.checkbox(&mut along, tr!("Copy lyrics files too (.lrc, .txt)"));
            if what.on_hover_text(tr!("Off: only the songs are copied. Lyrics inside a song's own file always stay in it.")).changed() {
                self.state.phone_songs_only = !along;
                self.save_state();
            }
            ui.add_space(6.0);
            let note = tr!("Your likes and dislikes go along. Nothing on the phone is deleted.");
            let note = ui.add(egui::Label::new(RichText::new(note).color(pal.secondary).small()).truncate());
            note.on_hover_text(tr!("A song you marked on the phone keeps its mark."));
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_enabled_ui(some && fits && !busy, |ui| send = pill(ui, pal, Icon::Phone, tr!("Copy to Phone")).clicked());
            ui.add_space(8.0);
            ui.vertical(|ui| {
                let note = if !fits {
                    Some(tr!("There is not enough room on the phone. Select fewer songs."))
                } else if busy {
                    Some(tr!("Songs are being copied to another phone now."))
                } else {
                    None
                };
                ui.add_space(if note.is_some() { 0.0 } else { 7.0 });
                let mut parts = vec![format!("{} ({})", plural(t.songs, "song"), fmt_bytes(t.bytes as f64))];
                if t.lists > 0 {
                    parts.push(count(t.lists, n_!("1 playlist"), n_!("{n} playlists")));
                }
                if t.likes > 0 {
                    parts.push(count(t.likes, n_!("1 like"), n_!("{n} likes")));
                }
                if t.dislikes > 0 {
                    parts.push(count(t.dislikes, n_!("1 dislike"), n_!("{n} dislikes")));
                }
                if lyrics > 0 {
                    parts.push(count(lyrics, n_!("the lyrics of 1 song that is there"), n_!("the lyrics of {n} songs that are there")));
                }
                ui.add(egui::Label::new(RichText::new(parts.join(" · ")).color(pal.text)).truncate());
                if let Some(n) = note {
                    ui.label(RichText::new(n).color(pal.accent).small());
                }
            });
        });
        send
    }
}

/// How much of the library is on the phone, in words and as a bar.
fn share(ui: &mut Ui, pal: &Palette, plan: &Plan, inv: &Inventory) {
    let mut line = if plan.missing.is_empty() {
        tr!("All {n} songs of your library are on the phone.", n = number(plan.songs.len())).to_string()
    } else {
        tr!(
            "{there} of your {all} songs are on the phone. {n} are not ({size}).",
            there = number(plan.there.len()),
            all = number(plan.songs.len()),
            n = number(plan.missing.len()),
            size = fmt_bytes(plan.missing.values().sum::<u64>() as f64)
        )
        .to_string()
    };
    if let Some(f) = inv.free {
        line.push(' ');
        line.push_str(&tr!("The phone has {size} free.", size = fmt_bytes(f as f64)));
    }
    ui.label(RichText::new(line).color(pal.text));
    ui.add_space(2.0);
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(bar, CornerRadius::same(3), pal.lcd);
    let part = plan.there.len() as f32 / plan.songs.len().max(1) as f32;
    if part > 0.0 {
        let done = Rect::from_min_size(bar.min, vec2((bar.width() * part).max(6.0), bar.height()));
        ui.painter().rect_filled(done, CornerRadius::same(3), pal.accent);
    }
    ui.add_space(8.0);
}

/// Why nothing shows.
fn nothing(v: &PhoneView, plan: &Plan) -> &'static str {
    if !v.query.trim().is_empty() {
        tr!("Nothing matches the search.")
    } else if v.view == View::Lists {
        match v.show {
            _ if plan.lists.is_empty() => tr!("You have no playlists with songs yet."),
            Show::There => tr!("None of your playlists are on the phone."),
            _ => tr!("All of your playlists are on the phone."),
        }
    } else {
        match v.show {
            Show::There => tr!("None of these songs are on the phone."),
            _ => tr!("All of these songs are on the phone."),
        }
    }
}

fn set_title(set: &Set) -> String {
    if set.title.trim().is_empty() {
        tr!("Songs without an album").to_string()
    } else {
        tr_name(&set.title).to_string()
    }
}

/// "12 songs · 340 MB", "3 of 12 songs on the phone" or "12 songs".
fn songs_text(c: &Card) -> String {
    let songs = plural(c.songs, "song");
    if c.missing.is_empty() {
        songs
    } else if c.missing.len() == c.songs {
        format!("{songs} · {}", fmt_bytes(c.bytes as f64))
    } else {
        tr!("{there} of {n} on the phone", there = number(c.songs - c.missing.len()), n = songs).to_string()
    }
}

/// The tick box at the left of the row `rect`; true when it was clicked.  `on` None: some of its
/// songs are ticked.
fn tick(ui: &mut Ui, rect: Rect, id: impl std::hash::Hash + std::fmt::Debug, on: Option<bool>) -> bool {
    let mut now = on.unwrap_or(false);
    let area = Rect::from_min_size(rect.min + vec2(8.0, 0.0), vec2(24.0, rect.height()));
    ui.scope_builder(egui::UiBuilder::new().max_rect(area).id_salt(id).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.add(egui::Checkbox::without_text(&mut now).indeterminate(on.is_none())).changed()
    })
    .inner
}

/// The tick of a card, seen on any picture.
fn tick_circle(ui: &Ui, pal: &Palette, at: egui::Pos2, on: Option<bool>, hovered: bool) {
    let p = ui.painter();
    let r = if hovered { 13.5 } else { 12.5 };
    if on == Some(false) {
        p.circle(at, r, pal.bg, Stroke::new(1.5, pal.secondary));
        return;
    }
    p.circle(at, r, pal.accent, Stroke::new(2.0, Color32::WHITE));
    if on == Some(true) {
        let points = [vec2(-5.0, 0.3), vec2(-1.6, 3.8), vec2(5.2, -3.6)].map(|d| at + d).to_vec();
        p.add(egui::Shape::line(points, Stroke::new(2.3, pal.on_accent)));
    } else {
        p.line_segment([at - vec2(5.0, 0.0), at + vec2(5.0, 0.0)], Stroke::new(2.5, pal.on_accent));
    }
}

/// The mark of what is on the phone, in the place of a tick; `card`: on a picture.
fn on_phone(ui: &Ui, pal: &Palette, rect: Rect, card: bool) {
    if card {
        ui.painter().circle(rect.center(), 12.5, pal.bg, Stroke::new(1.0, pal.separator));
    }
    icons::paint(ui.painter(), rect.shrink(if card { 6.0 } else { 2.0 }), Icon::Phone, pal.secondary);
}

fn row_back(ui: &Ui, pal: &Palette, rect: Rect, i: usize) {
    if ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.row_hover);
    } else if i % 2 == 1 {
        ui.painter().rect_filled(rect, CornerRadius::same(6), pal.zebra);
    }
}
