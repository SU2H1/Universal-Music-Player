//! A phone's album and artist pages and its card sheets (issue #13 item 9; the user's asks of
//! 2026-12-13, with screenshots of another app as layout ideas only, the design kept our own):
//! "Album page should be like this but no description for now. Make the artist page the same but
//! the picture should be the latest album photo for now"; its top-right ⋯ gives "album
//! properties, acquire like dislike etc" on a floating card headed by the cover, the title, the
//! artist and a small line (songs | length | year), with a row of an icon and a label each.
//!
//! The page: the cover across the whole width at the top, fading into a background tinted from
//! the cover (`jacketcolour::backdrop()`), Back and ⋯ over it, then the centred title, the artist
//! (a link), a small line (genre · year · format), Shuffle, Play and + (add to a playlist or a
//! mood), and the songs numbered, each with its ⋯. The whole page scrolls.

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Frame, Margin, Rect, RichText, Sense, Stroke, Ui};
use realhires::i18n::{self, tr_name};
use realhires::musiclib::{self, Album};
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{Page, Player};

/// What a phone's card sheet is for (`Phone::card_sheet`).
#[derive(Clone, Debug, PartialEq)]
pub enum CardSheet {
    /// an album's options (its key)
    Album(String),
    /// an artist's or album artist's options (the kind, the name)
    Group(&'static str, String),
    /// add songs to a playlist or a mood (the songs, what they are: an album's or a song's title)
    AddTo(Vec<String>, String),
}

/// The height of a song's row on an album page.
const TRACK_ROW: f32 = 52.0;
/// The round buttons over the cover (Back, ⋯).
const OVER: f32 = 38.0;

/// The colour of the page under a cover: the cover's colour made a page's background
/// (`jacketcolour::backdrop()`, its top), or the theme's background before it is known.
fn tint(p: &Player, key: &str, pal: &Palette) -> Color32 {
    match p.covers.colour(key) {
        Some(c) => {
            let ([r, g, b], _) = realhires::jacketcolour::backdrop(c, pal.dark);
            Color32::from_rgb(r, g, b)
        }
        None => pal.bg,
    }
}

/// `rect` fading from clear at its top to `to` at its bottom.
fn fade(p: &egui::Painter, rect: Rect, to: Color32) {
    let mut m = egui::Mesh::default();
    let mid = rect.top() + rect.height() * 0.55;
    let half = to.gamma_multiply(0.6);
    m.colored_vertex(rect.left_top(), Color32::TRANSPARENT);
    m.colored_vertex(rect.right_top(), Color32::TRANSPARENT);
    m.colored_vertex(pos2(rect.left(), mid), half);
    m.colored_vertex(pos2(rect.right(), mid), half);
    m.colored_vertex(rect.left_bottom(), to);
    m.colored_vertex(rect.right_bottom(), to);
    m.add_triangle(0, 1, 2);
    m.add_triangle(2, 1, 3);
    m.add_triangle(2, 3, 4);
    m.add_triangle(4, 3, 5);
    p.add(m);
}

/// A round button over the cover: a dark ring of glass with a white icon.
fn over_button(ui: &mut Ui, at: Rect, icon: Icon, id: &str, tip: &str) -> egui::Response {
    let resp = ui.interact(at, ui.id().with(("phone-hero", id)), Sense::click());
    let fill = if resp.is_pointer_button_down_on() { Color32::from_black_alpha(150) } else { Color32::from_black_alpha(95) };
    ui.painter().circle_filled(at.center(), at.width() / 2.0, fill);
    icons::paint(ui.painter(), at.shrink(10.0), icon, Color32::WHITE);
    resp.on_hover_text(tip)
}

/// A round button of the page (Shuffle, +): the icon on a faint disc.
fn round_button(ui: &mut Ui, pal: &Palette, icon: Icon, size: f32, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let fill = if resp.is_pointer_button_down_on() { pal.text.gamma_multiply(0.25) } else { pal.text.gamma_multiply(0.12) };
    ui.painter().circle_filled(r.center(), size / 2.0, fill);
    icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(size * 0.45, size * 0.45)), icon, pal.text);
    resp.on_hover_text(tip)
}

/// The page's Play: a wide pill in the accent colour.
fn play_pill(ui: &mut Ui, pal: &Palette, width: f32, height: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let fill = if resp.is_pointer_button_down_on() { pal.accent.gamma_multiply(0.8) } else { pal.accent };
    ui.painter().rect_filled(r, CornerRadius::same((height / 2.0) as u8), fill);
    let label = ui.painter().layout_no_wrap(tr!("Play").to_string(), look::title(16.0), Color32::WHITE);
    let icon = 20.0;
    let w = icon + 8.0 + label.size().x;
    let x = r.center().x - w / 2.0;
    icons::paint(ui.painter(), Rect::from_center_size(pos2(x + icon / 2.0, r.center().y), vec2(icon, icon)), Icon::Play, Color32::WHITE);
    ui.painter().galley(pos2(x + icon + 8.0, r.center().y - label.size().y / 2.0), label, Color32::WHITE);
    resp
}

/// "FLAC · Hi-Res Lossless", "Lossless" or "MP3 320 kbps": the format of an album's songs (the
/// first song's).
fn format_line(a: &Album) -> String {
    let Some(t) = a.tracks.first() else { return String::new() };
    let quality = crate::player::quality_label(t);
    if t.is_lossy || t.codec.is_empty() {
        quality
    } else {
        format!("{} · {quality}", t.codec.to_uppercase())
    }
}

impl Player {
    /// Whether a phone shows the page with a cover at its top (an album's, an artist's): it has
    /// no bar at the top then, its Back is over the cover.
    pub(crate) fn phone_hero(&self) -> bool {
        match &self.page {
            Page::Album(k) => self.lib.album_index.contains_key(k),
            Page::Group(kind, name) => matches!(*kind, "artists" | "album_artists") && self.lib.find_group(kind, name).is_some(),
            _ => false,
        }
    }

    /// The top of a phone's album or artist page: the picture across the page fading into
    /// `bg`, the title, the line under it, the small line, then Shuffle, Play and +. Returns
    /// which of them was tapped: 0 Shuffle, 1 Play, 2 +.
    #[allow(clippy::too_many_arguments)]
    fn hero_top(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        picture: Option<&egui::TextureHandle>,
        bg: Color32,
        title: &str,
        line: Option<(String, Vec<String>)>,
        small: &str,
    ) -> Option<usize> {
        let w = ui.available_width();
        let (crect, _) = ui.allocate_exact_size(vec2(w, w), Sense::hover());
        crate::player::cover(ui.painter(), crect, picture, title, 0);
        fade(ui.painter(), Rect::from_min_max(pos2(crect.left(), crect.top() + crect.height() * 0.45), crect.max), bg);
        let mut tapped = None;
        Frame::new().inner_margin(Margin::symmetric(20, 0)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(title).font(look::title(24.0)).color(pal.text)).wrap());
                if let Some((text, names)) = line {
                    let r = ui.add(egui::Label::new(RichText::new(text).font(look::title(17.0)).color(pal.accent)).sense(Sense::click()));
                    self.phone.hits.push(("hero_artist", r.rect));
                    if names.len() > 1 {
                        // several artists: which one's page
                        egui::Popup::menu(&r).show(|ui| {
                            for n in &names {
                                if ui.button(tr_name(n)).clicked() {
                                    self.open_artist(n);
                                    ui.close();
                                }
                            }
                        });
                    } else if r.clicked() {
                        if let Some(n) = names.first() {
                            self.open_artist(n);
                        }
                    }
                }
                if !small.is_empty() {
                    ui.add(egui::Label::new(RichText::new(small).font(look::text(13.0)).color(pal.secondary)).wrap());
                }
                ui.add_space(14.0);
                let (side, play_w, gap) = (46.0, (w * 0.42).clamp(120.0, 200.0), 18.0);
                let row = side * 2.0 + play_w + gap * 2.0;
                ui.allocate_ui_with_layout(vec2(row, side), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let s = round_button(ui, pal, Icon::Shuffle, side, tr!("Shuffle"));
                    self.phone.hits.push(("hero_shuffle", s.rect));
                    let p = play_pill(ui, pal, play_w, side);
                    self.phone.hits.push(("hero_play", p.rect));
                    let a = round_button(ui, pal, Icon::Plus, side, tr!("Add to a Playlist…"));
                    self.phone.hits.push(("hero_add", a.rect));
                    tapped = [s.clicked(), p.clicked(), a.clicked()].iter().position(|c| *c);
                });
                ui.add_space(14.0);
            });
        });
        tapped
    }

    /// Back and ⋯ over the top of the page (they stay where they are while it scrolls).
    fn hero_buttons(&mut self, ui: &mut Ui, panel: Rect, sheet: crate::phonealbum::CardSheet) {
        let back = Rect::from_min_size(panel.min + vec2(12.0, 10.0), vec2(OVER, OVER));
        let more = Rect::from_min_size(pos2(panel.right() - 12.0 - OVER, panel.top() + 10.0), vec2(OVER, OVER));
        let b = over_button(ui, back, Icon::Back, "back", tr!("Back"));
        self.phone.hits.push(("back", back));
        if b.clicked() {
            self.phone_back();
        }
        let m = over_button(ui, more, Icon::More, "more", tr!("More"));
        self.phone.hits.push(("hero_more", more));
        if m.clicked() {
            self.phone.card_sheet = Some(sheet);
            self.phone.sheet_more = false;
        }
    }

    /// A phone's album page (`album_page()` on a phone).
    pub(crate) fn phone_album_page(&mut self, ui: &mut Ui, pal: &Palette, idx: usize) {
        let a: Album = self.lib.albums[idx].clone();
        let key = a.key.clone();
        let panel = ui.max_rect();
        let bg = tint(self, &key, pal);
        ui.painter().rect_filled(ui.clip_rect(), CornerRadius::ZERO, bg);
        let picture = self.covers.get_large(&key, &self.lib.album_paths[idx]);
        let paths: Vec<String> = a.tracks.iter().map(|t| t.path.clone()).collect();
        let names = {
            let v = musiclib::split_artists(&a.artist, &self.lib.known);
            if v.is_empty() { vec![a.artist.clone()] } else { v }
        };
        let genre = if a.genre.trim().is_empty() { String::new() } else { tr_name(&a.genre).to_string() };
        let small: Vec<String> = [genre, a.year.clone(), format_line(&a)].into_iter().filter(|s| !s.is_empty()).collect();
        let title = tr_name(&a.title).to_string();
        egui::ScrollArea::vertical().id_salt(("phone-album", &key)).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let line = Some((tr_name(&a.artist).to_string(), names.clone()));
            match self.hero_top(ui, pal, picture.as_ref(), bg, &title, line, &small.join(" · ")) {
                Some(0) => self.shuffle_list(paths.clone(), &a.title),
                Some(1) => self.play_in_order(paths.clone(), &a.title),
                Some(2) => self.phone.card_sheet = Some(CardSheet::AddTo(paths.clone(), a.title.clone())),
                _ => {}
            }
            Frame::new().inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| {
                if self.phone_choosing() {
                    self.choosing_bar(ui, pal, &paths);
                }
                self.track_rows(ui, pal, &a, &paths);
                let refs: Vec<&realhires::musiclib::Track> = a.tracks.iter().collect();
                ui.add_space(10.0);
                ui.label(RichText::new(crate::pages::minutes(&refs)).color(pal.secondary));
                ui.add_space(24.0);
            });
        });
        self.hero_buttons(ui, panel, CardSheet::Album(key));
    }

    /// The songs of an album numbered (a heading per disc when it has several), each with its ⋯
    /// (the song's menu; for one of several songs chosen, theirs). A tap plays the album from
    /// the song, holding one chooses it (`phone_row_taps()`).
    fn track_rows(&mut self, ui: &mut Ui, pal: &Palette, a: &Album, paths: &[String]) {
        let w = ui.available_width();
        let discs = a.tracks.iter().map(|t| t.disc).filter(|d| *d > 0).collect::<std::collections::BTreeSet<_>>().len() > 1;
        let now = self.now.as_ref().map(|n| n.path.clone());
        let several = self.chosen_in(paths);
        let (mut play, mut held) = (None, None);
        let mut disc = None;
        self.phone.rows.clear();
        for (i, t) in a.tracks.iter().enumerate() {
            if discs && disc != Some(t.disc) {
                disc = Some(t.disc);
                ui.add_space(8.0);
                ui.label(RichText::new(tr!("Disc {n}", n = t.disc)).font(look::title(15.0)).color(pal.secondary));
            }
            let (rect, resp) = ui.allocate_exact_size(vec2(w, TRACK_ROW), Sense::click());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let p = ui.painter_at(rect);
            if resp.is_pointer_button_down_on() || self.song_chosen(&t.path) {
                p.rect_filled(rect, CornerRadius::same(8), pal.selection);
            }
            let more_rect = Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(40.0, 44.0));
            let more = ui.interact(more_rect, ui.id().with(("phone-track-more", i)), Sense::click());
            icons::paint(&p, Rect::from_center_size(more_rect.center(), vec2(20.0, 20.0)), Icon::More, pal.secondary);
            egui::Popup::menu(&more).show(|ui| {
                if several.len() > 1 && several.contains(&t.path) {
                    self.songs_menu(ui, &several, paths);
                } else {
                    self.song_menu_in(ui, &t.path, paths);
                }
            });
            self.phone.rows.push((t.path.clone(), rect, more_rect));
            let playing = now.as_deref() == Some(t.path.as_str());
            let colour = if playing { pal.accent } else { pal.text };
            let number = if t.track > 0 { t.track.to_string() } else { (i + 1).to_string() };
            p.text(pos2(rect.left() + 26.0, rect.center().y), Align2::RIGHT_CENTER, number, look::text(15.0), if playing { pal.accent } else { pal.secondary });
            let left = rect.left() + 40.0;
            let room = (more_rect.left() - 6.0 - left).max(20.0);
            let title = crate::pages::elided(ui, &t.display_title(), look::text(16.0), colour, room);
            // the song's own artist under its title where it differs from the album's
            let own = (t.display_artist() != a.artist).then(|| crate::pages::elided(ui, &tr_name(&t.display_artist()), look::text(12.0), pal.secondary, room));
            let h = title.size().y + own.as_ref().map(|g| g.size().y + 2.0).unwrap_or(0.0);
            let top = rect.center().y - h / 2.0;
            let th = title.size().y;
            p.galley(pos2(left, top), title, colour);
            if let Some(g) = own {
                p.galley(pos2(left, top + th + 2.0), g, pal.secondary);
            }
            if i + 1 < a.tracks.len() {
                p.line_segment([pos2(left, rect.bottom() - 0.5), pos2(rect.right(), rect.bottom() - 0.5)], Stroke::new(0.5, pal.secondary.gamma_multiply(0.35)));
            }
            if resp.long_touched() {
                held = Some(t.path.clone());
            } else if resp.clicked() && !more.clicked() {
                play = Some(t.path.clone());
            }
        }
        self.phone_row_taps(paths, &a.title, held, play);
    }

    /// A phone's artist (album artist) page (`group_item_page()` on a phone): the cover of the
    /// artist's latest album at the top, "N albums · M songs", Shuffle, Play and +, then the
    /// artist's albums, two across.
    pub(crate) fn phone_artist_page(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str, gi: usize) {
        let name = self.lib.groups(kind)[gi].name.clone();
        let albums = self.lib.group_albums.get(kind).and_then(|v| v.get(gi)).cloned().unwrap_or_default();
        let songs = self.lib.groups(kind)[gi].tracks.len();
        let panel = ui.max_rect();
        let latest = self.latest_album(&albums);
        let (bg, picture) = match latest {
            Some(i) => {
                let key = self.lib.albums[i].key.clone();
                (tint(self, &key, pal), self.covers.get_large(&key, &self.lib.album_paths[i]))
            }
            None => (pal.bg, None),
        };
        ui.painter().rect_filled(ui.clip_rect(), CornerRadius::ZERO, bg);
        let counts = tr!("{a} · {b}", a = crate::player::plural(albums.len(), "album"), b = crate::player::plural(songs, "song"));
        let title = crate::player::group_label(kind, &name);
        egui::ScrollArea::vertical().id_salt(("phone-artist", kind, &name)).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let tapped = self.hero_top(ui, pal, picture.as_ref(), bg, &title, None, &counts);
            if tapped.is_some() {
                let list = self.group_songs(kind, &name);
                match tapped {
                    Some(0) => self.shuffle_list(list, &name),
                    Some(1) => self.play_in_order(list, &name),
                    _ => self.phone.card_sheet = Some(CardSheet::AddTo(list, name.clone())),
                }
            }
            Frame::new().inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| {
                ui.label(RichText::new(tr!("Albums")).font(look::title(20.0)).color(pal.text));
                ui.add_space(4.0);
                let gap = 14.0;
                let size = ((ui.available_width() - gap) / 2.0).floor();
                for pair in albums.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for &a in pair {
                            self.album_card(ui, pal, a, size);
                        }
                    });
                    ui.add_space(8.0);
                }
                ui.add_space(24.0);
            });
        });
        self.hero_buttons(ui, panel, CardSheet::Group(kind, name));
    }

    /// The songs of an artist (genre…), album after album.
    pub(crate) fn group_songs(&self, kind: &str, name: &str) -> Vec<String> {
        let Some(i) = self.lib.find_group(kind, name) else { return vec![] };
        let mut tracks = self.lib.groups(kind)[i].tracks.clone();
        musiclib::album_sorted(&mut tracks);
        tracks.into_iter().map(|t| t.path).collect()
    }

    // ------------------------------------------------------------- card sheets ---

    /// The card sheet open (`Phone::card_sheet`): a card floating over the page, which is
    /// dimmed; a tap beside it closes it.
    pub(crate) fn phone_card_sheet(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(sheet) = self.phone.card_sheet.clone() else { return };
        let screen = ctx.content_rect();
        let mut close = false;
        egui::Area::new(egui::Id::new("phone-card-sheet")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
            let (all, shade) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(all, CornerRadius::ZERO, Color32::from_black_alpha(120));
            if shade.clicked() {
                close = true;
            }
            let w = (screen.width() - 32.0).min(440.0);
            let h_id = egui::Id::new("phone-card-sheet-height");
            let h: f32 = ui.data(|d| d.get_temp(h_id)).unwrap_or(screen.height() * 0.5);
            let most = screen.height() - 80.0;
            let top = (screen.center().y - h.min(most) / 2.0).max(screen.top() + 40.0);
            let card = Rect::from_min_size(pos2(screen.center().x - w / 2.0, top), vec2(w, most));
            ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
                let inner = Frame::new()
                    .fill(pal.sidebar)
                    .corner_radius(CornerRadius::same(18))
                    .inner_margin(Margin::same(14))
                    .shadow(egui::Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(90) })
                    .show(ui, |ui| {
                        ui.set_width(w - 28.0);
                        egui::ScrollArea::vertical().id_salt("phone-card-sheet-rows").max_height(most - 28.0).auto_shrink([false, true]).show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let done = match &sheet {
                                CardSheet::Album(key) => self.album_sheet(ui, pal, key),
                                CardSheet::Group(kind, name) => self.group_sheet(ui, pal, kind, name),
                                CardSheet::AddTo(paths, title) => self.add_sheet(ui, pal, paths, title),
                            };
                            if done {
                                close = true;
                            }
                        });
                    });
                self.phone.hits.push(("card_sheet", inner.response.rect));
                ui.data_mut(|d| d.insert_temp(h_id, inner.response.rect.height()));
            });
        });
        // a row that opened another sheet (+ → Add to…) keeps that one
        if close && self.phone.card_sheet.as_ref() == Some(&sheet) {
            self.phone.card_sheet = None;
            self.phone.sheet_more = false;
        }
    }

    /// The head of a card sheet: the picture, the title, the line under it, the small line.
    fn sheet_head(&mut self, ui: &mut Ui, pal: &Palette, picture: Option<egui::TextureHandle>, round: bool, title: &str, line: &str, small: &str) {
        ui.horizontal(|ui| {
            let side = 64.0;
            let (r, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
            crate::player::cover(ui.painter(), r, picture.as_ref(), title, if round { 32 } else { 6 });
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width());
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(title).font(look::title(17.0)).color(pal.text)).truncate());
                if !line.is_empty() {
                    ui.add(egui::Label::new(RichText::new(line).font(look::text(13.0)).color(pal.text)).truncate());
                }
                if !small.is_empty() {
                    ui.add(egui::Label::new(RichText::new(small).font(look::text(12.0)).color(pal.secondary)).truncate());
                }
            });
        });
        ui.add_space(10.0);
        let r = ui.available_rect_before_wrap();
        ui.painter().line_segment([pos2(r.left(), r.top()), pos2(r.right(), r.top())], Stroke::new(1.0, pal.secondary.gamma_multiply(0.3)));
        ui.add_space(6.0);
    }

    /// The options of an album on a phone. True when one was chosen (the sheet closes).
    fn album_sheet(&mut self, ui: &mut Ui, pal: &Palette, key: &str) -> bool {
        let Some(&idx) = self.lib.album_index.get(key) else { return true };
        let a = self.lib.albums[idx].clone();
        let paths: Vec<String> = a.tracks.iter().map(|t| t.path.clone()).collect();
        let picture = self.covers.get(key, &self.lib.album_paths[idx]);
        let refs: Vec<&realhires::musiclib::Track> = a.tracks.iter().collect();
        let total: f64 = refs.iter().map(|t| t.duration.max(0.0)).sum();
        let small: Vec<String> =
            [crate::player::plural(paths.len(), "song"), crate::player::fmt_time(total), a.year.clone()].into_iter().filter(|s| !s.is_empty()).collect();
        self.sheet_head(ui, pal, picture, false, &tr_name(&a.title), &tr_name(&a.artist), &small.join(" | "));
        let title = a.title.clone();
        let mut done = false;
        if sheet_row(ui, pal, Icon::UpNext, tr!("Play Next"), true, "sheet_play_next") {
            self.queue_songs(&paths, true);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Playlist, tr!("Add to Queue"), true, "sheet_queue") {
            self.queue_songs(&paths, false);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Plus, tr!("Add to a Playlist…"), true, "sheet_add") {
            self.phone.card_sheet = Some(CardSheet::AddTo(paths.clone(), title.clone()));
            return true;
        }
        let liked = !paths.is_empty() && paths.iter().all(|p| self.state.is_liked(p));
        if sheet_row(ui, pal, if liked { Icon::HeartFilled } else { Icon::Heart }, if liked { tr!("Unlike") } else { tr!("Like") }, true, "sheet_like") {
            self.like_songs(&paths, !liked);
            done = true;
        }
        let disliked = !paths.is_empty() && paths.iter().all(|p| self.state.is_disliked(p));
        if sheet_row(ui, pal, Icon::ThumbDown, if disliked { tr!("Remove dislike") } else { tr!("Dislike") }, true, "sheet_dislike") {
            self.dislike_songs(&paths, !disliked);
            done = true;
        }
        if self.connlib.is_connected() {
            // 2.16: another computer's library: its songs' tags, covers and files are changed there
            self.menu_elsewhere(ui);
            return done;
        }
        let item = format!("album:{key}");
        let home = self.state.is_home_pinned(&item);
        if sheet_row(ui, pal, Icon::Home, if home { tr!("Unpin from Home") } else { tr!("Pin to Home") }, true, "sheet_home") {
            self.state.set_home_pinned(&item, !home);
            self.save_state();
            done = true;
        }
        if sheet_row(ui, pal, Icon::Info, tr!("Album Properties…"), self.edit_info.is_none(), "sheet_properties") {
            self.edit_album_info(&a);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Search, tr!("Acquire Metadata…"), self.mb_win.is_none(), "sheet_metadata") {
            self.musicbrainz_album(&a);
            done = true;
        }
        if !self.phone.sheet_more {
            if sheet_row(ui, pal, Icon::More, tr!("More"), true, "sheet_more") {
                self.phone.sheet_more = true;
            }
            return done;
        }
        // More: the rest of the album's menu (a phone leaves out the desktop tools: Tag Tools,
        // Convert, Burn to CD; the user's choice of 2026-12-13 for the song menu)
        if sheet_row(ui, pal, Icon::Lyrics, tr!("Get lyrics…"), true, "sheet_lyrics") {
            self.get_lyrics(paths.clone());
            done = true;
        }
        if sheet_row(ui, pal, Icon::Keys, tr!("Mark as Instrumental"), self.instrumental_rx.is_none(), "sheet_instrumental") {
            self.mark_songs_instrumental(paths.clone(), true);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Albums, tr!("Change Cover…"), true, "sheet_cover") {
            if let Some(first) = paths.first() {
                self.open_cover_window(first);
            }
            done = true;
        }
        if sheet_row(ui, pal, Icon::Speaker, tr!("ReplayGain Scan…"), self.rg_scan.is_none(), "sheet_replaygain") {
            self.replaygain_scan(&paths, title.clone());
            done = true;
        }
        let free = self.tag_job.as_ref().is_none_or(|j| j.done());
        if sheet_row(ui, pal, Icon::Genres, tr!("Merge into…"), free, "sheet_merge") {
            self.ask_merge_albums(vec![key.to_string()]);
            done = true;
        }
        let pinned = self.is_pinned("album", key);
        if sheet_row(ui, pal, Icon::Pin, if pinned { tr!("Unpin") } else { tr!("Pin to Top") }, true, "sheet_pin") {
            self.set_pinned("album", key, !pinned);
            done = true;
        }
        // the colour label and the cover searched online: their own small menus
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            self.label_menu(ui, "album", key);
            if let Some(first) = paths.first().cloned() {
                self.search_cover_menu(ui, &first);
            }
        });
        ui.add_space(4.0);
        if sheet_row(ui, pal, Icon::Close, tr!("Remove from Library"), true, "sheet_remove") {
            self.remove_from_library(&paths);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Close, tr!("Delete Album…"), !self.delete_busy(), "sheet_delete") {
            self.ask_delete(&paths, Some(&title));
            done = true;
        }
        done
    }

    /// The options of an artist (album artist) on a phone.
    fn group_sheet(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str, name: &str) -> bool {
        let Some(gi) = self.lib.find_group(kind, name) else { return true };
        let albums = self.lib.group_albums.get(kind).and_then(|v| v.get(gi)).cloned().unwrap_or_default();
        let picture = self.latest_album(&albums).and_then(|i| self.covers.get(&self.lib.albums[i].key, &self.lib.album_paths[i]));
        let paths = self.group_songs(kind, name);
        let small = format!("{} | {}", crate::player::plural(albums.len(), "album"), crate::player::plural(paths.len(), "song"));
        let word = if kind == "artists" { tr!("Artist") } else { tr!("Album artist") };
        self.sheet_head(ui, pal, picture, true, &crate::player::group_label(kind, name), word, &small);
        let mut done = false;
        if sheet_row(ui, pal, Icon::UpNext, tr!("Play Next"), true, "sheet_play_next") {
            self.queue_songs(&paths, true);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Playlist, tr!("Add to Queue"), true, "sheet_queue") {
            self.queue_songs(&paths, false);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Plus, tr!("Add to a Playlist…"), true, "sheet_add") {
            self.phone.card_sheet = Some(CardSheet::AddTo(paths.clone(), name.to_string()));
            return true;
        }
        if self.connlib.is_connected() {
            self.menu_elsewhere(ui);
            return done;
        }
        let pk = crate::pins::pin_kind(kind);
        let pinned = self.is_pinned(pk, name);
        if sheet_row(ui, pal, Icon::Pin, if pinned { tr!("Unpin") } else { tr!("Pin to Top") }, true, "sheet_pin") {
            self.set_pinned(pk, name, !pinned);
            done = true;
        }
        let free = self.tag_job.is_none();
        if sheet_row(ui, pal, Icon::Person, i18n::tr(crate::player::rename_texts(kind).menu), free, "sheet_rename") {
            self.ask_rename_group(kind, name);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Genres, tr!("Merge into…"), free, "sheet_merge") {
            self.ask_merge_groups(kind, vec![name.to_string()]);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Speaker, tr!("ReplayGain Scan…"), self.rg_scan.is_none(), "sheet_replaygain") {
            self.replaygain_scan(&paths, name.to_string());
            done = true;
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| self.label_menu(ui, crate::pins::pin_kind(kind), name));
        done
    }

    /// Add songs to a playlist or a mood (the page's +): a row per playlist (ticked when it has
    /// every one of them already), New Playlist…, then the moods (ticked as on the song menu).
    fn add_sheet(&mut self, ui: &mut Ui, pal: &Palette, paths: &[String], title: &str) -> bool {
        let first = paths.first().and_then(|p| self.lib.album_of(p)).map(|a| a.key.clone());
        let picture = first.and_then(|k| self.lib.album_index.get(&k).copied()).and_then(|i| self.covers.get(&self.lib.albums[i].key, &self.lib.album_paths[i]));
        self.sheet_head(ui, pal, picture, false, &tr_name(title), &crate::player::plural(paths.len(), "song"), "");
        let mut done = false;
        ui.label(RichText::new(tr!("Playlists")).font(look::title(14.0)).color(pal.secondary));
        let lists: Vec<(String, String, bool)> = self
            .state
            .playlists
            .iter()
            .map(|p| {
                let has: std::collections::HashSet<&str> = p.songs.iter().map(String::as_str).collect();
                (p.id.clone(), p.name.clone(), !paths.is_empty() && paths.iter().all(|x| has.contains(x.as_str())))
            })
            .collect();
        for (i, (id, name, all_in)) in lists.iter().enumerate() {
            let icon = if *all_in { Icon::Check } else { Icon::Playlist };
            if sheet_row_n(ui, pal, icon, name, !*all_in, ("sheet_playlist", i)) {
                self.add_to_playlist(id, paths);
                done = true;
            }
        }
        if sheet_row(ui, pal, Icon::Plus, tr!("New Playlist…"), true, "sheet_new_playlist") {
            self.ask_name(tr!("New Playlist"), tr!("New Playlist"), crate::player::NameAction::NewPlaylist(paths.to_vec()));
            done = true;
        }
        if self.connlib.is_connected() {
            return done; // 2.16: moods are this computer's own
        }
        ui.add_space(8.0);
        ui.label(RichText::new(tr!("Moods")).font(look::title(14.0)).color(pal.secondary));
        for (i, m) in realhires::moods::MOODS.iter().enumerate() {
            let on = !paths.is_empty() && paths.iter().all(|x| self.moods.map.get(x).is_some_and(|s| s.in_mood(m)));
            if sheet_row_n(ui, pal, if on { Icon::Check } else { Icon::Mood }, &i18n::tr(m), true, ("sheet_mood", i)) {
                if on {
                    self.set_song_mood(paths, &format!("{}{m}", realhires::moods::NOT));
                } else {
                    self.set_song_mood(paths, m);
                }
                done = true;
            }
        }
        done
    }

    /// Like (or unlike) every song of `paths`.
    pub(crate) fn like_songs(&mut self, paths: &[String], on: bool) {
        for p in paths {
            if !self.foreign(p) {
                self.state.set_liked(p, on);
            }
        }
        self.likes_gen += 1;
        self.save_state();
    }

    /// Dislike (or stop disliking) every song of `paths`.
    pub(crate) fn dislike_songs(&mut self, paths: &[String], on: bool) {
        for p in paths {
            if !self.foreign(p) {
                self.state.set_disliked(p, on);
            }
        }
        self.likes_gen += 1;
        self.save_state();
        if let Some(q) = self.queue.as_mut() {
            q.disliked = self.state.disliked.iter().cloned().collect();
        }
        self.update_next();
    }
}

/// A row of a card sheet: an icon and a label, 48 points high. True when tapped.
fn sheet_row(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, enabled: bool, id: &'static str) -> bool {
    sheet_row_n(ui, pal, icon, label, enabled, (id, 0))
}

fn sheet_row_n(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, enabled: bool, id: (&'static str, usize)) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
    let resp = ui.interact(r, ui.id().with(id), if enabled { Sense::click() } else { Sense::hover() });
    if enabled && (resp.is_pointer_button_down_on() || resp.hovered()) {
        ui.painter().rect_filled(r, CornerRadius::same(10), pal.row_hover);
    }
    let colour = if enabled { pal.text } else { pal.secondary.gamma_multiply(0.6) };
    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(22.0, 22.0)), icon, colour);
    let g = crate::pages::elided(ui, label, look::text(16.0), colour, r.width() - 60.0);
    ui.painter().galley(pos2(r.left() + 50.0, r.center().y - g.size().y / 2.0), g, colour);
    enabled && resp.clicked()
}
