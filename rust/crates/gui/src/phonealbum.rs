//! A phone's album and artist pages and its pop-out menus (issue #13 item 9; the user's asks of
//! 2026-12-13, with screenshots of another app as layout ideas only, the design kept our own):
//! "Album page should be like this but no description for now. Make the artist page the same but
//! the picture should be the latest album photo for now"; its top-right ⋯ gives "album
//! properties, acquire like dislike etc" on a floating card headed by the cover, the title, the
//! artist and a small line (songs | length | year), with a row of an icon and a label each.
//! Since the user's words of 2026-12-14 ("make it pop out like how the EQ design is", "+ button
//! option should pop out as well", "How about .. buttons popping") every ⋯, ⋮ and + of these
//! pages and of the phone's song rows and full-screen player pops out of its button
//! (`egui::Popup::menu`), More opening in place; there are no card sheets.
//!
//! The page: the cover across the whole width at the top, fading into a background tinted from
//! the cover (`jacketcolour::backdrop()`), Back and ⋯ over it, then the centred title, the artist
//! (a link), a small line (genre · year · format), Shuffle, Play and + (add to a playlist or a
//! mood), and the songs numbered, each with its ⋯. The whole page scrolls.

use egui::{pos2, vec2, Align2, Color32, CornerRadius, Frame, Margin, Rect, RichText, Sense, Stroke, Ui};
use realhires::i18n::{self, tr_name};
use realhires::musiclib::{self, Album};
use realhires::{n_, tr};

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{Page, Player};
use crate::webinfo::Picture;

/// Whose options pop out of an album's or artist's page's ⋯ (`hero_buttons()`).
#[derive(Clone, Debug, PartialEq)]
pub enum HeroMenu {
    /// an album's options (its key)
    Album(String),
    /// an artist's or album artist's options (the kind, the name)
    Group(&'static str, String),
    /// a playlist's options (its id; APK 1.2)
    Playlist(String),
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

/// The lines of an artist's description on a phone before MORE (Android 1.3.0).
const ABOUT_LINES: usize = 2;

/// The page's colour for a picture of the colour `c` (as `tint()` for a cover).
fn colour_tint(c: Option<[u8; 3]>, pal: &Palette) -> Color32 {
    match c {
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

/// Where an album's or an artist's page is drawn and clipped: `panel` reaching up under the
/// status bar when nothing but the status bar is above it, so the cover starts at the screen's
/// top edge and scrolls on under the status bar, as the full-screen player's does (the user's
/// report on 1.0 of 2026-12-14, "Weird cut off": the cover started under a band and was cut
/// there as the page scrolled). Back and ⋯ stay below the status bar (`hero_buttons()`).
fn under_status_bar(ui: &Ui, panel: Rect) -> (Rect, Rect) {
    let screen = ui.ctx().viewport_rect();
    let clip = ui.clip_rect();
    let safe_top = ui.ctx().content_rect().top();
    if (panel.top() - safe_top).abs() > 0.5 || screen.top() >= panel.top() - 0.5 {
        return (panel, clip);
    }
    (
        Rect::from_min_max(pos2(panel.left(), screen.top()), panel.max),
        Rect::from_min_max(pos2(clip.left(), screen.top()), clip.max),
    )
}

/// The page's background and its scrolled content in `area` (`under_status_bar()`), then a
/// light shade of `bg` under the status bar, so that its icons read on a bright cover.
fn hero_page<R>(ui: &mut Ui, panel: Rect, bg: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let (area, clip) = under_status_bar(ui, panel);
    crate::phone::painter_in(ui, clip).rect_filled(clip, CornerRadius::ZERO, bg);
    let inner = ui
        .scope_builder(egui::UiBuilder::new().max_rect(area).id_salt("phone-hero-page"), |ui| {
            ui.set_clip_rect(clip);
            add(ui)
        })
        .inner;
    if area.top() < panel.top() {
        let shade = Rect::from_min_max(clip.min, pos2(clip.right(), panel.top() + 8.0));
        crate::phoneplayer::gradient(&crate::phone::painter_in(ui, clip), shade, &[(0.0, bg.gamma_multiply(0.45)), (1.0, bg.gamma_multiply(0.0))]);
    }
    inner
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
            Page::Group(kind, name) => crate::webinfo::is_person(kind, name) && self.lib.find_group(kind, name).is_some(),
            _ => false,
        }
    }

    /// The top of a phone's album or artist page: the picture across the page fading into
    /// `bg`, the title, the line under it, the small line, then Shuffle, Play and +. Returns
    /// which of them was tapped (0 Shuffle, 1 Play) and the + button, whose playlists and moods
    /// pop out of it (`phone_add_popup()`).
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
    ) -> (Option<usize>, Option<egui::Response>) {
        let w = ui.available_width();
        let (crect, _) = ui.allocate_exact_size(vec2(w, w), Sense::hover());
        crate::player::cover(ui.painter(), crect, picture, title, 0);
        fade(ui.painter(), Rect::from_min_max(pos2(crect.left(), crect.top() + crect.height() * 0.45), crect.max), bg);
        let mut tapped = None;
        let mut add = None;
        Frame::new().inner_margin(Margin::symmetric(20, 0)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(title).font(look::title(24.0)).color(pal.text)).wrap());
                if let Some((text, names)) = line {
                    let r = ui.add(egui::Label::new(RichText::new(text).font(look::title(17.0)).color(pal.accent)).sense(Sense::click()));
                    self.phone.hits.push(("hero_artist", r.rect));
                    if names.len() > 1 {
                        // several artists: which one's page
                        crate::popmenu::menu(&r, false, |ui| {
                            for n in &names {
                                if crate::popmenu::item(ui, Icon::Person, &crate::samenames::shown_name(n), true) {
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
                    let a = round_button(ui, pal, Icon::Plus, side, tr!("Add to Playlist or Mood…"));
                    self.phone.hits.push(("hero_add", a.rect));
                    tapped = [s.clicked(), p.clicked()].iter().position(|c| *c);
                    add = Some(a);
                });
                ui.add_space(14.0);
            });
        });
        (tapped, add)
    }

    /// Back and ⋯ over the top of the page (they stay where they are while it scrolls).
    fn hero_buttons(&mut self, ui: &mut Ui, pal: &Palette, panel: Rect, menu: HeroMenu) {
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
            self.phone.sheet_more = false;
        }
        // the options pop out of ⋯ as a song's do (the user's word of 2026-12-14: "How about ..
        // buttons popping")
        let tall = popup_height(&m);
        egui::Popup::menu(&m).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(HERO_POPUP_W).show(|ui| {
            self.hero_popup(ui, pal, &menu, false, tall);
        });
    }

    /// The options of an album or an artist (genre, composer, year) in a pop-out menu `tall` high
    /// at most; `card`: of a card, which has no Play and Shuffle of its own (they come first).
    fn hero_popup(&mut self, ui: &mut Ui, pal: &Palette, menu: &HeroMenu, card: bool, tall: f32) {
        ui.set_width(HERO_POPUP_W);
        ui.spacing_mut().item_spacing.y = 0.0;
        let inner = egui::ScrollArea::vertical().id_salt("phone-hero-popup").max_height(tall).min_scrolled_height(tall).show(ui, |ui| match menu {
            HeroMenu::Album(key) => self.album_sheet(ui, pal, key, card),
            HeroMenu::Group(kind, name) => self.group_sheet(ui, pal, kind, name, card),
            HeroMenu::Playlist(id) => self.playlist_sheet(ui, pal, id),
        });
        if inner.inner {
            ui.close();
        }
    }

    /// APK 1.2 (the user's report of 2026-12-14: holding an album on an artist's page opened the
    /// desktop's menu, with Merge into…, Tag Tools…, Convert… and Burn to CD…; "Make sure
    /// everything is consistent"): holding a card on a phone (an album's, an artist's, a
    /// genre's…, or a genre's link on Search) pops its options out of it, as its page's ⋯ does.
    pub(crate) fn phone_card_popup(&mut self, resp: &egui::Response, pal: &Palette, menu: HeroMenu) {
        if resp.long_touched() || resp.secondary_clicked() {
            self.phone.sheet_more = false;
        }
        let tall = popup_height(resp);
        egui::Popup::context_menu(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(HERO_POPUP_W).show(|ui| {
            self.hero_popup(ui, pal, &menu, true, tall);
        });
    }

    /// The same options popping out of a ⋯ button (a genre's, composer's or year's page).
    /// `card`: with Play and Shuffle first (of chosen cards, which have none of their own).
    pub(crate) fn phone_more_popup(&mut self, button: &egui::Response, pal: &Palette, menu: HeroMenu, card: bool) {
        if button.clicked() {
            self.phone.sheet_more = false;
        }
        let tall = popup_height(button);
        egui::Popup::menu(button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(HERO_POPUP_W).show(|ui| {
            self.hero_popup(ui, pal, &menu, card, tall);
        });
    }

    /// A phone's album page (`album_page()` on a phone).
    pub(crate) fn phone_album_page(&mut self, ui: &mut Ui, pal: &Palette, idx: usize) {
        let a: Album = self.lib.albums[idx].clone();
        let key = a.key.clone();
        let panel = ui.max_rect();
        let bg = tint(self, &key, pal);
        let picture = self.covers.get_large(&key, &self.lib.album_paths[idx]);
        let paths: Vec<String> = a.tracks.iter().map(|t| t.path.clone()).collect();
        let names = self.lib.artists_of_album(&a);
        let genre = if a.genre.trim().is_empty() { String::new() } else { tr_name(&a.genre).to_string() };
        let small: Vec<String> = [genre, a.year.clone(), format_line(&a)].into_iter().filter(|s| !s.is_empty()).collect();
        let title = tr_name(&a.title).to_string();
        hero_page(ui, panel, bg, |ui| egui::ScrollArea::vertical().id_salt(("phone-album", &key)).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let line = Some((tr_name(&a.artist).to_string(), names.clone()));
            let (tapped, add) = self.hero_top(ui, pal, picture.as_ref(), bg, &title, line, &small.join(" · "));
            match tapped {
                Some(0) => self.shuffle_list(paths.clone(), &a.title),
                Some(1) => self.play_in_order(paths.clone(), &a.title),
                _ => {}
            }
            if let Some(add) = add {
                self.phone_add_popup(&add, pal, |_| paths.clone());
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
        }));
        self.hero_buttons(ui, pal, panel, HeroMenu::Album(key));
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
            // ⋯ on one of several chosen songs: their menu; on one song its pop-out menu
            if several.len() > 1 && several.contains(&t.path) {
                self.phone_songs_popup(&more, pal, &several);
            } else {
                self.phone_song_popup(&more, pal, &t.path, paths, false);
            }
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

    /// A phone's artist (album artist) page (`group_item_page()` on a phone): the artist's
    /// picture at the top, "N albums · M songs", Shuffle, Play and +, the artist's description,
    /// then the artist's albums, two across. The picture is the photo the user chose, else the
    /// artist's photo from the internet, else the cover of the artist's latest album (Android
    /// 1.3.0, the user's ask of 2026-12-15: "Also get artist picture", as the desktop's pages
    /// have had since 2.32), or album covers where those were chosen (`person_picture()`).
    /// Android 1.18.0 (the user's ask of 2026-12-27, "Composer page should also be like artist
    /// page"): a composer's page too, with the composer's songs under the albums.
    pub(crate) fn phone_artist_page(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str, gi: usize) {
        let name = self.lib.groups(kind)[gi].name.clone();
        let albums = self.lib.group_albums.get(kind).and_then(|v| v.get(gi)).cloned().unwrap_or_default();
        let songs = self.lib.groups(kind)[gi].tracks.len();
        let panel = ui.max_rect();
        let about = self.artist_known(kind, &name, &albums).map(|k| k.entry.clone()).filter(|e| !e.text.trim().is_empty());
        let (bg, picture) = match (self.person_picture(kind, &name, &albums), self.latest_album(&albums)) {
            (Picture::Chosen(tex, colour) | Picture::Photo { tex, colour, .. }, _) => (colour_tint(colour, pal), Some(tex)),
            (Picture::Covers, Some(i)) => {
                let key = self.lib.albums[i].key.clone();
                (tint(self, &key, pal), self.covers.get_large(&key, &self.lib.album_paths[i]))
            }
            _ => (pal.bg, None),
        };
        let counts = tr!("{a} · {b}", a = crate::player::plural(albums.len(), "album"), b = crate::player::plural(songs, "song"));
        let title = crate::player::group_label(kind, &name);
        hero_page(ui, panel, bg, |ui| egui::ScrollArea::vertical().id_salt(("phone-artist", kind, &name)).auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let (tapped, add) = self.hero_top(ui, pal, picture.as_ref(), bg, &title, None, &counts);
            if tapped.is_some() {
                let list = self.group_songs(kind, &name);
                match tapped {
                    Some(0) => self.shuffle_list(list, &name),
                    _ => self.play_in_order(list, &name),
                }
            }
            if let Some(add) = add {
                // (the songs are gathered only while the menu is open)
                self.phone_add_popup(&add, pal, |p: &Player| p.group_songs(kind, &name));
            }
            if let Some(e) = &about {
                Frame::new().inner_margin(Margin::symmetric(20, 0)).show(ui, |ui| {
                    self.phone_about(ui, pal, bg, &format!("phone-artist:{kind}:{name}"), e);
                });
                ui.add_space(16.0);
            }
            Frame::new().inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| {
                ui.label(RichText::new(tr!("Albums")).font(look::title(20.0)).color(pal.text));
                self.hidden_albums_link(ui, pal, kind, &name); // 2.42, and the hidden ones last
                ui.add_space(4.0);
                let gap = 14.0;
                let size = ((ui.available_width() - gap) / 2.0).floor();
                let mut grid = albums.clone();
                grid.extend(self.hidden_albums_shown(kind, gi));
                for pair in grid.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for &a in pair {
                            self.album_card(ui, pal, a, size);
                        }
                    });
                    ui.add_space(8.0);
                }
                if kind == "composers" {
                    let sort = Some(self.song_sort);
                    let list = self.cached_list(&format!("group:{kind}:{name}"), sort, |p| {
                        crate::player::sort_tracks(p.lib.groups(kind)[gi].tracks.iter().collect(), sort).iter().map(|t| t.path.clone()).collect()
                    });
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr!("Songs")).font(look::title(20.0)).color(pal.text));
                    ui.add_space(4.0);
                    self.phone_song_rows_in_page(ui, pal, &list, &name);
                }
                ui.add_space(24.0);
            });
        }));
        self.hero_buttons(ui, pal, panel, HeroMenu::Group(kind, name));
    }

    /// An artist's description on a phone (Android 1.3.0, the user's ask of 2026-12-15: "Add
    /// concise artist description on artist page", another app's page as the idea): two lines
    /// under Shuffle, Play and +, fading out before MORE at the end of the second; a tap shows it
    /// all with its Wikipedia link (the article it comes from), and another tap folds it again.
    /// `bg`: the page's colour, which the text fades into. `id`: what the unfolding is kept by.
    fn phone_about(&mut self, ui: &mut Ui, pal: &Palette, bg: Color32, id: &str, e: &realhires::webinfo::Entry) {
        let open = self.webinfo.expanded.contains(id);
        let width = ui.available_width();
        let mut job = egui::text::LayoutJob::single_section(e.text.trim().to_string(), egui::TextFormat::simple(look::text(14.0), pal.text));
        job.wrap.max_width = width;
        if !open {
            job.wrap.max_rows = ABOUT_LINES;
            job.wrap.overflow_character = None;
        }
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let cut = !open && galley.elided;
        let (rect, resp) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::click());
        ui.painter().galley(rect.min, galley.clone(), pal.text);
        self.phone.hits.push(("artist_about", rect));
        if cut {
            // MORE at the end of the last line, the text fading into the page before it
            let more = ui.painter().layout_no_wrap(tr!("MORE").to_string(), look::title(12.5), pal.text);
            let row = galley.rows.last().map_or(rect, |r| r.rect().translate(rect.min.to_vec2()));
            let at = Rect::from_min_size(pos2(rect.right() - more.size().x, row.center().y - more.size().y / 2.0), more.size());
            let solid = Rect::from_min_max(pos2(at.left() - 6.0, row.top()), pos2(rect.right(), row.bottom()));
            let fade_w = 36.0;
            let mut m = egui::Mesh::default();
            for (x, c) in [(solid.left() - fade_w, bg.gamma_multiply(0.0)), (solid.left(), bg)] {
                m.colored_vertex(pos2(x, solid.top()), c);
                m.colored_vertex(pos2(x, solid.bottom()), c);
            }
            m.add_triangle(0, 1, 2);
            m.add_triangle(2, 1, 3);
            ui.painter().add(m);
            ui.painter().rect_filled(solid, CornerRadius::ZERO, bg);
            ui.painter().galley(at.min, more, pal.text);
            self.phone.hits.push(("artist_more", at));
        }
        if resp.clicked() && (cut || open) {
            if open {
                self.webinfo.expanded.remove(id);
            } else {
                self.webinfo.expanded.insert(id.to_string());
            }
        }
        if open {
            ui.add_space(6.0);
            let w = ui.add(egui::Label::new(RichText::new("Wikipedia").font(look::text(13.0)).color(pal.accent).underline()).sense(Sense::click()));
            self.phone.hits.push(("artist_wikipedia", w.rect));
            if w.clicked() {
                self.open_link(&e.url);
            }
        }
    }

    /// The songs of an artist (genre…), album after album.
    pub(crate) fn group_songs(&self, kind: &str, name: &str) -> Vec<String> {
        let Some(i) = self.lib.find_group(kind, name) else { return vec![] };
        let mut tracks = self.lib.groups(kind)[i].tracks.clone();
        musiclib::album_sorted(&mut tracks);
        tracks.into_iter().map(|t| t.path).collect()
    }

    // ------------------------------------------------------------- pop-out menus ---

    /// The head of an album's or artist's pop-out menu: the picture, the title, the line under
    /// it, the small line.
    pub(crate) fn sheet_head(&mut self, ui: &mut Ui, pal: &Palette, picture: Option<egui::TextureHandle>, round: bool, title: &str, line: &str, small: &str) {
        self.sheet_head_with(ui, pal, |_, p, r| crate::player::cover(p, r, picture.as_ref(), title, if round { 32 } else { 6 }), title, line, small);
    }

    /// `sheet_head()` with a picture `draw` paints into its square.
    fn sheet_head_with(&mut self, ui: &mut Ui, pal: &Palette, draw: impl FnOnce(&mut Self, &egui::Painter, Rect), title: &str, line: &str, small: &str) {
        ui.horizontal(|ui| {
            let side = 64.0;
            let (r, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
            let painter = ui.painter().clone();
            draw(self, &painter, r);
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

    /// The top of a playlist's page on a phone (APK 1.2, the user's ask of 2026-12-14 for no
    /// computer buttons left over: the page had the computer's Rename… and Delete… buttons beside
    /// a small cover): the cover in the middle (a tap: Playlist Cover…), the name, the songs and
    /// length, then Shuffle, Play and ⋯ (its options popping out). `songs`: the songs shown.
    pub(crate) fn phone_playlist_head(&mut self, ui: &mut Ui, pal: &Palette, id: &str, name: &str, all: &[String], songs: &[String], meta: &str) {
        let w = ui.available_width();
        ui.vertical_centered(|ui| {
            let side = (w * 0.62).clamp(160.0, 260.0);
            let (crect, cresp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
            let painter = ui.painter().clone();
            self.playlist_cover(&painter, crect, id, all, name, 10);
            if cresp.clicked() {
                self.open_playlist_cover(Some(id));
            }
            ui.add_space(12.0);
            ui.add(egui::Label::new(RichText::new(name).font(look::title(22.0)).color(pal.text)).wrap());
            ui.add(egui::Label::new(RichText::new(meta).font(look::text(13.0)).color(pal.secondary)).wrap());
            ui.add_space(14.0);
            let (side, play_w, gap) = (46.0, (w * 0.42).clamp(120.0, 200.0), 18.0);
            let row = side * 2.0 + play_w + gap * 2.0;
            ui.allocate_ui_with_layout(vec2(row, side), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let s = round_button(ui, pal, Icon::Shuffle, side, tr!("Shuffle"));
                self.phone.hits.push(("playlist_shuffle", s.rect));
                let p = play_pill(ui, pal, play_w, side);
                self.phone.hits.push(("playlist_play", p.rect));
                let m = round_button(ui, pal, Icon::More, side, tr!("More"));
                self.phone.hits.push(("playlist_more", m.rect));
                if !songs.is_empty() && s.clicked() {
                    self.shuffle_list(songs.to_vec(), name);
                }
                if !songs.is_empty() && p.clicked() {
                    self.play_in_order(songs.to_vec(), name);
                }
                self.phone_more_popup(&m, pal, HeroMenu::Playlist(id.to_string()), false);
            });
            ui.add_space(14.0);
        });
    }

    /// A playlist's options on a phone (holding its card; APK 1.2): Play, Shuffle, Rename…,
    /// Playlist Cover…, Delete…, and Unpin for one pinned already; no Burn to CD, no Pin to Top
    /// and no colour label (the user's words of 2026-12-14). True when one was chosen.
    fn playlist_sheet(&mut self, ui: &mut Ui, pal: &Palette, id: &str) -> bool {
        let Some(pl) = self.state.playlist(id).cloned() else { return true };
        let songs: Vec<String> = self.playlist_songs(id).into_iter().filter(|s| self.lib.track(s).is_some()).collect();
        let small = crate::player::plural(songs.len(), "song");
        let (name, all) = (pl.name.clone(), pl.songs.clone());
        self.sheet_head_with(ui, pal, |p, painter, r| p.playlist_cover(painter, r, id, &all, &name, 6), &pl.name, tr!("Playlist"), &small);
        let mut done = false;
        if sheet_row(ui, pal, Icon::Play, tr!("Play"), !songs.is_empty(), "sheet_play") {
            self.play_list(songs.clone(), songs.first().map(String::as_str), &pl.name);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Shuffle, tr!("Shuffle"), !songs.is_empty(), "sheet_shuffle") {
            self.shuffle_list(songs.clone(), &pl.name);
            done = true;
        }
        if sheet_row(ui, pal, Icon::UpNext, tr!("Play Next"), !songs.is_empty(), "sheet_play_next") {
            self.queue_songs(&songs, true);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Playlist, tr!("Add to Queue"), !songs.is_empty(), "sheet_queue") {
            self.queue_songs(&songs, false);
            done = true;
        }
        done |= self.download_row(ui, pal, "sheet_download", &songs); // Android 1.10
        menu_line(ui, pal);
        if sheet_row(ui, pal, Icon::Note, tr!("Rename…"), true, "sheet_rename") {
            self.ask_name(tr!("Rename Playlist"), &pl.name, crate::player::NameAction::RenamePlaylist(id.to_string()));
            done = true;
        }
        if sheet_row(ui, pal, Icon::Albums, tr!("Playlist Cover…"), true, "sheet_playlist_cover") {
            self.open_playlist_cover(Some(id));
            done = true;
        }
        if self.is_pinned("playlist", id) && sheet_row(ui, pal, Icon::Pin, tr!("Unpin"), true, "sheet_pin") {
            self.set_pinned("playlist", id, false);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Trash, tr!("Delete…"), true, "sheet_delete") {
            self.confirm = Some(crate::player::ConfirmAction::DeletePlaylist(id.to_string()));
            done = true;
        }
        done
    }

    /// The options of an album on a phone (`card`: of its card, with Play and Shuffle). True when
    /// one was chosen (the menu closes).
    fn album_sheet(&mut self, ui: &mut Ui, pal: &Palette, key: &str, card: bool) -> bool {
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
        if card && sheet_row(ui, pal, Icon::Play, tr!("Play"), true, "sheet_play") {
            self.play_list(paths.clone(), None, &title);
            done = true;
        }
        if card && sheet_row(ui, pal, Icon::Shuffle, tr!("Shuffle"), true, "sheet_shuffle") {
            self.shuffle_list(paths.clone(), &title);
            done = true;
        }
        if sheet_row(ui, pal, Icon::UpNext, tr!("Play Next"), true, "sheet_play_next") {
            self.queue_songs(&paths, true);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Playlist, tr!("Add to Queue"), true, "sheet_queue") {
            self.queue_songs(&paths, false);
            done = true;
        }
        // (no Add to a Playlist: the page's + does it, the user's word of 2026-12-14: "Why is
        // there a add to playlist when there's a + button already")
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
        // 2.42: on an artist's page, the album hidden from it or shown there again
        if let Some((artist, hidden)) = self.hide_album_offer(idx) {
            let label = if hidden { tr!("Show on This Artist's Page") } else { tr!("Hide from This Artist's Page") };
            if sheet_row(ui, pal, Icon::Person, label, true, "sheet_hide_album") {
                self.set_album_hidden(&artist, key, !hidden);
                done = true;
            }
        }
        // 2.62: or by another artist of that name
        if let Some((artist, tag)) = self.same_name_offer(idx) {
            if let Some(tag) = tag {
                if sheet_row(ui, pal, Icon::Person, &tr!("Same Artist as “{name}”", name = tag), true, "sheet_same_artist") {
                    self.give_album(&tag, &tag, key);
                    done = true;
                }
            }
            // (shorter than the desktop's entry, whose last word did not fit)
            if sheet_row(ui, pal, Icon::Person, tr!("Different Artist, Same Name…"), true, "sheet_other_artist") {
                self.ask_same_name(&artist, idx);
                done = true;
            }
        }
        // (Android 1.12: of another computer's library too, `connsong.rs`)
        let item = format!("album:{key}");
        let home = self.state.is_home_pinned(&item);
        if sheet_row(ui, pal, Icon::Home, if home { tr!("Unpin from Home") } else { tr!("Pin to Home") }, true, "sheet_home") {
            self.state.set_home_pinned(&item, !home);
            self.save_state();
            done = true;
        }
        if self.connlib.is_connected() {
            done |= self.download_row(ui, pal, "sheet_download", &paths);
            // 2.16: another computer's library: its songs' tags, covers and files are changed there
            self.menu_elsewhere(ui);
            return done;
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
        // (no Merge into… on a phone: albums are merged by choosing them on the Albums page, then
        // Merge; the user's asks of 2026-12-13 and 2026-12-14)
        // no Pin to Top on a phone (the user's word of 2026-12-14); Unpin for one pinned already
        if self.is_pinned("album", key) && sheet_row(ui, pal, Icon::Pin, tr!("Unpin"), true, "sheet_pin") {
            self.set_pinned("album", key, false);
            done = true;
        }
        // the cover searched online: its two places as rows under a small heading, not a menu
        // beside the menu (no colour label on a phone, the user's word of 2026-12-14)
        if let Some(first) = paths.first().cloned() {
            menu_line(ui, pal);
            menu_caption(ui, pal, tr!("Search Cover Online"));
            if sheet_row(ui, pal, Icon::Search, tr!("MusicBrainz…"), true, "sheet_cover_mb") {
                self.open_cover_search(&first);
                done = true;
            }
            if sheet_row(ui, pal, Icon::Network, tr!("Google Images"), true, "sheet_cover_google") {
                self.search_cover_google(&first);
                done = true;
            }
            menu_line(ui, pal);
        }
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

    /// A phone's menu of the song `path`, popping out of the button `button` as the EQ tab's ⋮
    /// does (the user's asks of 2026-12-14: "Can you make the ... options more cleaner, seems
    /// clunky", "Can you make it pop out like how the EQ design is?"): rows of an icon and a
    /// label, More opening in place (no menu beside it); a tap beside it closes it.
    /// `rows`: the list it is in, for Properties…' Previous and Next.
    pub(crate) fn phone_song_popup(&mut self, button: &egui::Response, pal: &Palette, path: &str, rows: &[String], in_player: bool) {
        if button.clicked() {
            self.phone.sheet_more = false;
            self.phone.sheet_add = false;
        }
        let playlist = if in_player { None } else { self.table_playlist.clone() };
        let tall = popup_height(button);
        egui::Popup::menu(button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(POPUP_W).show(|ui| {
            ui.set_width(POPUP_W);
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt("phone-song-popup").max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
                // Add to Playlist or Mood… shows them in place of the rows
                let chose = if self.phone.sheet_add {
                    self.phone_add_menu(ui, pal, &[path.to_string()])
                } else {
                    self.phone_song_menu(ui, pal, path, rows, in_player, playlist.as_deref())
                };
                if chose {
                    ui.close();
                }
            });
        });
    }

    /// A song's menu where a computer opens it with a right click (a row of Your Stats, a day of
    /// the calendar, a card): on a phone a held finger pops the phone's menu out of it (APK 1.2:
    /// egui opens a right click's menu on a long touch too, which showed the computer's menu on
    /// the phone, the user's report of 2026-12-14).
    pub(crate) fn song_context(&mut self, resp: &egui::Response, path: &str) {
        if !crate::phone::is_phone(&resp.ctx) {
            resp.context_menu(|ui| self.song_menu(ui, path));
            return;
        }
        if resp.long_touched() || resp.secondary_clicked() {
            self.phone.sheet_more = false;
            self.phone.sheet_add = false;
        }
        let pal = look::current(&resp.ctx);
        let tall = popup_height(resp);
        let rows = [path.to_string()];
        egui::Popup::context_menu(resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(POPUP_W).show(|ui| {
            ui.set_width(POPUP_W);
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt("phone-song-hold").max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
                let chose = if self.phone.sheet_add {
                    self.phone_add_menu(ui, &pal, &rows)
                } else {
                    self.phone_song_menu(ui, &pal, path, &rows, false, None)
                };
                if chose {
                    ui.close();
                }
            });
        });
    }

    /// The playlists and moods popping out of a + button (the user's word of 2026-12-14: "+
    /// button option should pop out as well"), as a song's ⋯ does; `paths` gives the songs, only
    /// while it is open.
    pub(crate) fn phone_add_popup(&mut self, button: &egui::Response, pal: &Palette, paths: impl FnOnce(&Player) -> Vec<String>) {
        let tall = popup_height(button);
        egui::Popup::menu(button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(POPUP_W).show(|ui| {
            ui.set_width(POPUP_W);
            ui.spacing_mut().item_spacing.y = 0.0;
            let paths = paths(self);
            egui::ScrollArea::vertical().id_salt("phone-add-popup").max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
                if self.phone_add_menu(ui, pal, &paths) {
                    ui.close();
                }
            });
        });
    }

    /// The menu of several chosen songs on a phone (the ⋮ of the bar while choosing, or of a
    /// chosen row), popping out as a song's does, with the same rules: no Colour Label, no
    /// computer tools (Tag Tools, Convert, Burn, Check their quality, Show in folder, the
    /// add-ons), the rarer options under More.
    pub(crate) fn phone_songs_popup(&mut self, button: &egui::Response, pal: &Palette, paths: &[String]) {
        if button.clicked() {
            self.phone.sheet_more = false;
            self.phone.sheet_add = false;
        }
        let tall = popup_height(button);
        egui::Popup::menu(button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(POPUP_W).show(|ui| {
            ui.set_width(POPUP_W);
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt("phone-songs-popup").max_height(tall).min_scrolled_height(tall).show(ui, |ui| {
                let chose = if self.phone.sheet_add { self.phone_add_menu(ui, pal, paths) } else { self.phone_songs_menu(ui, pal, paths) };
                if chose {
                    ui.close();
                }
            });
        });
    }

    /// The rows of `phone_songs_popup()`.  True when one was chosen.
    fn phone_songs_menu(&mut self, ui: &mut Ui, pal: &Palette, paths: &[String]) -> bool {
        let n = paths.len();
        let heading = crate::player::plural(n, "song");
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
        let text = tr!("{n} songs chosen", n = realhires::stats::thousands(n as i64));
        ui.painter().text(pos2(r.left() + 12.0, r.center().y), egui::Align2::LEFT_CENTER, text, look::title(13.0), pal.secondary);
        let mut done = false;
        if menu_row(ui, pal, Icon::Play, tr!("Play"), true, "songs_play") {
            self.play_list(paths.to_vec(), paths.first().map(String::as_str), tr!("Chosen songs"));
            done = true;
        }
        if menu_row(ui, pal, Icon::UpNext, tr!("Play Next"), true, "songs_play_next") {
            self.queue_songs(paths, true);
            done = true;
        }
        if menu_row(ui, pal, Icon::Playlist, tr!("Add to Queue"), true, "songs_queue") {
            self.queue_songs(paths, false);
            done = true;
        }
        if menu_row(ui, pal, Icon::Plus, tr!("Add to Playlist or Mood…"), true, "songs_add") {
            self.phone.sheet_add = true;
            return false;
        }
        let all_liked = paths.iter().all(|p| self.state.is_liked(p));
        if menu_row(ui, pal, if all_liked { Icon::HeartFilled } else { Icon::Heart }, if all_liked { tr!("Unlike") } else { tr!("Like") }, true, "songs_like") {
            self.like_songs(paths, !all_liked);
            done = true;
        }
        if let Some(id) = self.table_playlist.clone() {
            if menu_row(ui, pal, Icon::Close, tr!("Remove from this playlist"), true, "songs_list_remove") {
                self.state.remove_from_playlist(&id, paths);
                self.save_state();
                self.forget_chosen_songs();
                done = true;
            }
        }
        // 2.16: another computer's library in use: its songs are changed there
        if self.connlib.is_connected() {
            if self.download_row(ui, pal, "songs_download", paths) {
                self.forget_chosen_songs();
                done = true;
            }
            self.menu_elsewhere(ui);
            return done;
        }
        if menu_row(ui, pal, Icon::Info, tr!("Properties…"), self.edit_info.is_none(), "songs_properties") {
            self.edit_songs_info(paths);
            done = true;
        }
        if !self.phone.sheet_more {
            if menu_row(ui, pal, Icon::More, tr!("More"), true, "songs_more") {
                self.phone.sheet_more = true;
            }
        } else {
            if menu_row(ui, pal, Icon::Lyrics, tr!("Get lyrics…"), true, "songs_lyrics") {
                self.get_lyrics(paths.to_vec());
                done = true;
            }
            if menu_row(ui, pal, Icon::Keys, tr!("Mark as Instrumental"), self.instrumental_rx.is_none(), "songs_instrumental") {
                self.mark_songs_instrumental(paths.to_vec(), false);
                done = true;
            }
            let tracks: Vec<_> = paths.iter().filter_map(|p| self.lib.track(p)).collect();
            if !tracks.is_empty() {
                let book = tracks.iter().all(|t| self.is_audiobook(t));
                if menu_row(ui, pal, Icon::Book, if book { tr!("Remove from Audiobooks") } else { tr!("Add to Audiobooks") }, true, "songs_audiobook") {
                    self.set_audiobooks(paths, !book);
                    done = true;
                }
            }
            if menu_row(ui, pal, Icon::Search, tr!("Acquire Metadata…"), self.mb_win.is_none(), "songs_metadata") {
                self.open_musicbrainz(paths.to_vec(), false, heading.clone(), String::new());
                done = true;
            }
            if menu_row(ui, pal, Icon::Speaker, tr!("ReplayGain Scan…"), self.rg_scan.is_none(), "songs_replaygain") {
                self.replaygain_scan(paths, heading.clone());
                done = true;
            }
        }
        menu_line(ui, pal);
        if menu_row(ui, pal, Icon::Close, tr!("Remove from Library"), true, "songs_remove") {
            self.remove_from_library(paths);
            self.forget_chosen_songs();
            done = true;
        }
        let delete = i18n::fill(i18n::tr(n_!("Delete {n} Songs…")), &[("n", realhires::stats::thousands(n as i64))]);
        if menu_row(ui, pal, Icon::Close, &delete, !self.delete_busy(), "songs_delete") {
            self.ask_delete(paths, None);
            done = true;
        }
        done
    }

    /// The rows of `phone_add_popup()` (and of a song's menu after Add to Playlist or Mood…): a
    /// row per playlist (ticked when it has every song already), New Playlist…, then the moods
    /// (a tap puts the songs in or takes them out).  True when one was chosen.
    fn phone_add_menu(&mut self, ui: &mut Ui, pal: &Palette, paths: &[String]) -> bool {
        let head = |ui: &mut Ui, text: &str| {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
            ui.painter().text(pos2(r.left() + 12.0, r.center().y), egui::Align2::LEFT_CENTER, text, look::title(13.0), pal.secondary);
        };
        let mut done = false;
        head(ui, tr!("Playlists"));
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
            if menu_added_row(ui, pal, Icon::Playlist, name, *all_in, !*all_in, ("add_playlist", i)) {
                self.add_to_playlist(id, paths);
                done = true;
            }
        }
        if menu_row(ui, pal, Icon::Plus, tr!("New Playlist…"), true, "add_new_playlist") {
            self.ask_name(tr!("New Playlist"), tr!("New Playlist"), crate::player::NameAction::NewPlaylist(paths.to_vec()));
            done = true;
        }
        menu_line(ui, pal); // (2.58: of another computer's songs too, they are saved there)
        head(ui, tr!("Moods"));
        for (i, m) in self.mood_choices().iter().enumerate() {
            let on = !paths.is_empty() && paths.iter().all(|x| self.moods.map.get(x).is_some_and(|s| s.in_mood(m)));
            if menu_added_row(ui, pal, Icon::Mood, crate::moodpages::label_name("mood", m), on, true, ("add_mood", i)) {
                if on {
                    self.set_song_mood(paths, &format!("{}{m}", realhires::moods::NOT));
                } else {
                    self.set_song_mood(paths, m);
                }
                done = true;
            }
        }
        if menu_row(ui, pal, Icon::Plus, tr!("New Mood…"), true, "add_new_mood") {
            self.ask_new_mood(paths);
            done = true;
        }
        done
    }

    /// The rows of a song's menu on a phone (`phone_song_popup()`): the rarer ones under More,
    /// and none of the computer's tools (Check its quality, Convert, Burn, the add-ons).  True
    /// when one was chosen.
    fn phone_song_menu(&mut self, ui: &mut Ui, pal: &Palette, path: &str, rows: &[String], in_player: bool, playlist: Option<&str>) -> bool {
        let track = self.lib.track(path).cloned();
        let title = track.as_ref().map(|t| t.display_title()).unwrap_or_else(|| realhires::paths::file_name(path));
        let album = self.lib.album_of(path).map(|a| a.key.clone());
        let sheet_row = |ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, enabled: bool, id: &'static str| menu_row(ui, pal, icon, label, enabled, id);
        let one = [path.to_string()];
        let mut done = false;
        if in_player {
            // the Equalizer when it is not one of the tabs (no volume: the phone's own buttons
            // set it, the user's word of 2026-12-14 "no need for volume slider")
            if !self.phone_tabs().iter().any(|t| t == "eq") && sheet_row(ui, pal, Icon::Equalizer, tr!("Equalizer"), true, "sheet_eq") {
                self.full_screen_go(Page::Equalizer);
                return true;
            }
        } else {
            if sheet_row(ui, pal, Icon::UpNext, tr!("Play Next"), true, "sheet_play_next") {
                self.queue_songs(&one, true);
                done = true;
            }
            if sheet_row(ui, pal, Icon::Playlist, tr!("Add to Queue"), true, "sheet_queue") {
                self.queue_songs(&one, false);
                done = true;
            }
        }
        if self.foreign(path) {
            // 2.13 (item 10): a song of another computer is played here, never changed
            ui.add_space(6.0);
            ui.label(RichText::new(tr!("A song of another computer: it plays here, and is changed only there.")).weak());
            return done;
        }
        if !in_player {
            if sheet_row(ui, pal, Icon::Plus, tr!("Add to Playlist or Mood…"), true, "sheet_add") {
                self.phone.sheet_add = true;
                return false;
            }
            let liked = self.state.is_liked(path);
            if sheet_row(ui, pal, if liked { Icon::HeartFilled } else { Icon::Heart }, if liked { tr!("Unlike") } else { tr!("Like") }, true, "sheet_like") {
                self.toggle_like(path);
                done = true;
            }
            let disliked = self.state.is_disliked(path);
            if sheet_row(ui, pal, Icon::ThumbDown, if disliked { tr!("Remove dislike") } else { tr!("Dislike") }, true, "sheet_dislike") {
                self.toggle_dislike(path);
                done = true;
            }
        }
        // 2.16: a song of another computer's library in use: its files stay as they are
        let elsewhere = self.connlib.is_connected();
        let item = format!("song:{path}");
        let home = self.state.is_home_pinned(&item);
        if sheet_row(ui, pal, Icon::Home, if home { tr!("Unpin from Home") } else { tr!("Pin to Home") }, true, "sheet_home") {
            self.state.set_home_pinned(&item, !home);
            self.save_state();
            done = true;
        }
        if let Some(id) = playlist {
            if sheet_row(ui, pal, Icon::Close, tr!("Remove from this playlist"), true, "sheet_list_remove") {
                self.state.remove_from_playlist(id, &one);
                self.save_state();
                done = true;
            }
            if sheet_row(ui, pal, Icon::ChevronUp, tr!("Move up"), true, "sheet_list_up") {
                self.state.move_in_playlist(id, path, -1);
                self.save_state();
                done = true;
            }
            if sheet_row(ui, pal, Icon::ChevronDown, tr!("Move down"), true, "sheet_list_down") {
                self.state.move_in_playlist(id, path, 1);
                self.save_state();
                done = true;
            }
        }
        if !in_player {
            // (not on that album's own page, which is already open)
            if let Some(key) = album.as_ref().filter(|k| self.page != Page::Album((*k).clone())) {
                if sheet_row(ui, pal, Icon::Albums, tr!("Go to the album"), true, "sheet_album") {
                    self.go(Page::Album(key.clone()));
                    done = true;
                }
            }
        }
        if in_player && elsewhere {
            // (Android 1.9.2: this menu was empty for a song of another computer's library)
            if let Some(key) = album {
                if sheet_row(ui, pal, Icon::Albums, tr!("Go to the album"), true, "sheet_album") {
                    self.full_screen_go(Page::Album(key));
                    return true;
                }
            }
            let artist = track.as_ref().filter(|t| !t.artist.trim().is_empty());
            if let Some(name) = artist.and_then(|t| self.lib.artists_of(t).into_iter().next()) {
                if sheet_row(ui, pal, Icon::Person, tr!("Go to the artist"), true, "sheet_artist") {
                    self.leave_full_screen();
                    self.open_artist(&name);
                    return true;
                }
            }
        }
        // Android 1.10 (the full-screen player hides the line that says how far it is, so its
        // menu stays open and says it)
        done |= self.download_row(ui, pal, "sheet_download", &one) && !in_player;
        if elsewhere {
            // Android 1.12 (the user's report of 2026-12-26): what leaves its files alone
            if sheet_row(ui, pal, Icon::Info, tr!("Properties…"), track.is_some(), "sheet_properties") {
                self.open_connected_song(path);
                done = true;
            }
            done |= self.audiobook_row(ui, pal, &track);
            self.menu_elsewhere(ui);
            return done;
        }
        if sheet_row(ui, pal, Icon::Info, tr!("Properties…"), self.edit_info.is_none(), "sheet_properties") {
            self.edit_song_info_in(path, rows);
            done = true;
        }
        if !self.phone.sheet_more {
            if sheet_row(ui, pal, Icon::More, tr!("More"), true, "sheet_more") {
                self.phone.sheet_more = true;
            }
        } else {
            // no Pin to Top on a phone (the user's word of 2026-12-14: Pin to Home is the one);
            // Unpin for a song pinned already
            if self.is_pinned("song", path) && sheet_row(ui, pal, Icon::Pin, tr!("Unpin"), true, "sheet_pin") {
                self.set_pinned("song", path, false);
                done = true;
            }
            // 2.6 (1m): LRCGET's instrumental mark, by hand
            if sheet_row(ui, pal, Icon::Keys, tr!("Mark as Instrumental"), true, "sheet_instrumental") {
                self.mark_instrumental(path);
                done = true;
            }
            done |= self.audiobook_row(ui, pal, &track);
            // (no music video on a phone: the user's word of 2026-12-14 "remove music video
            // related stuff")
            // 2.18 (item 5): the song's track gain and peak written into it
            if sheet_row(ui, pal, Icon::Speaker, tr!("ReplayGain Scan…"), self.rg_scan.is_none(), "sheet_replaygain") {
                self.replaygain_scan(&one, title.clone());
                done = true;
            }
        }
        // 2.6 (1ab): hide the song, or move it to the Recycle Bin / Trash
        let known = track.is_some();
        let there = std::fs::symlink_metadata(path).is_ok();
        if known || there {
            menu_line(ui, pal);
        }
        if known && sheet_row(ui, pal, Icon::Close, tr!("Remove from Library"), true, "sheet_remove") {
            self.remove_from_library(&one);
            done = true;
        }
        if there && sheet_row(ui, pal, Icon::Close, tr!("Delete Song…"), !self.delete_busy(), "sheet_delete") {
            self.ask_delete(&one, None);
            done = true;
        }
        done
    }

    /// Add to Audiobooks or Remove from Audiobooks in a song's menu.  True when it was tapped.
    fn audiobook_row(&mut self, ui: &mut Ui, pal: &Palette, track: &Option<realhires::musiclib::Track>) -> bool {
        let Some(t) = track else { return false };
        let book = self.is_audiobook(t);
        let chosen = menu_row(ui, pal, Icon::Book, if book { tr!("Remove from Audiobooks") } else { tr!("Add to Audiobooks") }, true, "sheet_audiobook");
        if chosen {
            self.set_audiobooks(&[t.path.clone()], !book);
        }
        chosen
    }

    /// The options of an artist (album artist) on a phone.
    fn group_sheet(&mut self, ui: &mut Ui, pal: &Palette, kind: &'static str, name: &str, card: bool) -> bool {
        let Some(gi) = self.lib.find_group(kind, name) else { return true };
        let albums = self.lib.group_albums.get(kind).and_then(|v| v.get(gi)).cloned().unwrap_or_default();
        let round = crate::webinfo::is_person(kind, name);
        // (an artist's photo, Android 1.3.1; a composer's, 1.18.0)
        let picture = if round { self.artist_icon(kind, name, &albums) } else { self.latest_album(&albums).and_then(|i| self.covers.get(&self.lib.albums[i].key, &self.lib.album_paths[i])) };
        let paths = self.group_songs(kind, name);
        let small = format!("{} | {}", crate::player::plural(albums.len(), "album"), crate::player::plural(paths.len(), "song"));
        let word = match kind {
            "artists" => tr!("Artist"),
            "album_artists" => tr!("Album artist"),
            "genres" => tr!("Genre"),
            "composers" => tr!("Composer"),
            _ => tr!("Year"),
        };
        let label = crate::player::group_label(kind, name);
        self.sheet_head(ui, pal, picture, round, &label, word, &small);
        let mut done = false;
        if card && sheet_row(ui, pal, Icon::Play, tr!("Play"), !paths.is_empty(), "sheet_play") {
            self.play_in_order(paths.clone(), name);
            done = true;
        }
        if card && sheet_row(ui, pal, Icon::Shuffle, tr!("Shuffle"), !paths.is_empty(), "sheet_shuffle") {
            self.shuffle_list(paths.clone(), name);
            done = true;
        }
        if sheet_row(ui, pal, Icon::UpNext, tr!("Play Next"), true, "sheet_play_next") {
            self.queue_songs(&paths, true);
            done = true;
        }
        if sheet_row(ui, pal, Icon::Playlist, tr!("Add to Queue"), true, "sheet_queue") {
            self.queue_songs(&paths, false);
            done = true;
        }
        // (no Add to a Playlist: the page's + does it)
        if round {
            crate::popmenu::sub(ui, Icon::Person, tr!("Picture"), |ui| self.picture_menu(ui, kind, name)); // Android 1.18.0
        }
        if self.connlib.is_connected() {
            done |= self.download_row(ui, pal, "sheet_download", &paths);
            self.menu_elsewhere(ui);
            return done;
        }
        let pk = crate::pins::pin_kind(kind);
        // no Pin to Top on a phone (the user's word of 2026-12-14); Unpin for one pinned already
        if self.is_pinned(pk, name) && sheet_row(ui, pal, Icon::Pin, tr!("Unpin"), true, "sheet_pin") {
            self.set_pinned(pk, name, false);
            done = true;
        }
        let free = self.tag_job.is_none();
        if sheet_row(ui, pal, Icon::Person, i18n::tr(crate::player::rename_texts(kind).menu), free, "sheet_rename") {
            self.ask_rename_group(kind, name);
            done = true;
        }
        // (no Merge into… on a phone: they are merged by choosing them on their page, then Merge)
        // 2.9 (item 11): the Properties of the map genre a genre counts as
        if kind == "genres" && !crate::player::is_folder_group(kind, name) {
            let map = realhires::genremap::map();
            for (k, i) in map.positions_of(name).into_iter().enumerate() {
                let g = map.genres[i].name.clone();
                if sheet_row_n(ui, pal, Icon::Info, &tr!("Genre Map Properties of “{name}”…", name = g), true, ("sheet_map_genre", k)) {
                    self.open_map_genre_properties(&g);
                    done = true;
                }
            }
        }
        if sheet_row(ui, pal, Icon::Speaker, tr!("ReplayGain Scan…"), self.rg_scan.is_none(), "sheet_replaygain") {
            self.replaygain_scan(&paths, name.to_string());
            done = true;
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
        self.shuffle_adapts(None);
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
        self.shuffle_adapts(None);
        self.update_next();
    }
}

/// A row of a menu popping out of a button (`phone_song_popup()`), and its width.
const MENU_ROW: f32 = 42.0;
/// An album's or artist's pop-out menu is a little wider, for its picture and name.
const HERO_POPUP_W: f32 = 300.0;

/// How tall a pop-out menu may be: the room above or below its button. (An Area's ScrollArea
/// keeps last frame's height unless told its least height, so the menu grows when More opens.)
pub(crate) fn popup_height(button: &egui::Response) -> f32 {
    let screen = button.ctx.content_rect();
    let room = (button.rect.top() - screen.top()).max(screen.bottom() - button.rect.bottom()) - 24.0;
    room.min(screen.height() * 0.75).max(MENU_ROW * 3.0)
}
pub(crate) const POPUP_W: f32 = 264.0;

pub(crate) fn menu_row(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, enabled: bool, id: &'static str) -> bool {
    menu_row_n(ui, pal, icon, label, enabled, (id, 0))
}

pub(crate) fn menu_row_n(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, enabled: bool, id: (&'static str, usize)) -> bool {
    let id = ui.scope_id().with(id);
    menu_row_id(ui, pal, icon, label, enabled, id)
}

/// `menu_row_n()` with the row's own id.
pub(crate) fn menu_row_id(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, enabled: bool, id: egui::Id) -> bool {
    menu_row_in(ui, pal, icon, label, enabled, id, None)
}

/// Android 1.3.0 (the user's ask of 2026-12-15, "it's difficult to tell what's added at a glance,
/// colour the ones that are added"): a row of the + menu for a playlist or a mood, a tick and its
/// name in the accent colour once the songs are in it, else `icon` in the text's colour.
pub(crate) fn menu_added_row(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, added: bool, enabled: bool, id: (&'static str, usize)) -> bool {
    let id = ui.scope_id().with(id);
    let (icon, colour) = if added { (Icon::Check, Some(pal.accent)) } else { (icon, None) };
    menu_row_in(ui, pal, icon, label, enabled, id, colour)
}

/// A menu row; `colour` in place of the text's colour (the + menu's rows already added).
fn menu_row_in(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, enabled: bool, id: egui::Id, colour: Option<Color32>) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), MENU_ROW), Sense::hover());
    let resp = ui.interact(r, id, if enabled { Sense::click() } else { Sense::hover() });
    if enabled && (resp.is_pointer_button_down_on() || resp.hovered()) {
        ui.painter().rect_filled(r, CornerRadius::same(8), pal.row_hover);
    }
    let colour = colour.unwrap_or(if enabled { pal.text } else { pal.secondary.gamma_multiply(0.6) });
    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 17.0, r.center().y), vec2(20.0, 20.0)), icon, colour);
    let g = crate::pages::elided(ui, label, look::text(15.0), colour, r.width() - 52.0);
    ui.painter().galley(pos2(r.left() + 42.0, r.center().y - g.size().y / 2.0), g, colour);
    enabled && resp.clicked()
}

/// A thin line between a menu's groups of rows.
pub(crate) fn menu_line(ui: &mut Ui, pal: &Palette) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().line_segment([pos2(r.left() + 4.0, r.center().y), pos2(r.right() - 4.0, r.center().y)], Stroke::new(1.0, pal.secondary.gamma_multiply(0.3)));
}

/// A small grey heading over a group of a pop-out menu's rows.
pub(crate) fn menu_caption(ui: &mut Ui, pal: &Palette, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    ui.painter().text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, text, look::title(12.5), pal.secondary);
}

/// A pop-out menu's row that is on or off (a choice among several, or a setting), with a tick
/// at its right while on. True when tapped.
pub(crate) fn menu_tick_row(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, on: bool, enabled: bool, id: (&'static str, usize)) -> bool {
    let id = ui.scope_id().with(id);
    menu_tick_row_id(ui, pal, icon, label, on, enabled, id)
}

/// `menu_tick_row()` with the row's own id.
pub(crate) fn menu_tick_row_id(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, on: bool, enabled: bool, id: egui::Id) -> bool {
    let (top, right) = (ui.cursor().top(), ui.cursor().left() + ui.available_width());
    let tapped = menu_row_id(ui, pal, icon, label, enabled, id);
    if on {
        let r = Rect::from_min_size(pos2(right - 30.0, top + (MENU_ROW - 18.0) / 2.0), vec2(18.0, 18.0));
        icons::paint(ui.painter(), r, Icon::Check, if enabled { pal.accent } else { pal.secondary });
    }
    tapped
}

/// A row of an album's or artist's pop-out menu (as `menu_row()`).
fn sheet_row(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, enabled: bool, id: &'static str) -> bool {
    sheet_row_n(ui, pal, icon, label, enabled, (id, 0))
}

fn sheet_row_n(ui: &mut Ui, pal: &Palette, icon: Icon, label: &str, enabled: bool, id: (&'static str, usize)) -> bool {
    menu_row_n(ui, pal, icon, label, enabled, id)
}
