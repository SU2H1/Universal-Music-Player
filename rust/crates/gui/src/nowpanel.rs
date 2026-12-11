//! 2.28 (the user's screenshots of 2026-12-10, layout ideas only): the Mainstream layout's
//! Now Playing view, a panel at the right of the page instead of a page of its own.
//!
//! While a song is loaded it shows, from the top: where it plays from (a link to that page)
//! with Full screen and Hide at the right; the cover (a click opens the Cover window); the
//! title (a link to its album), the artists (each a link) and Like; a card with the lyrics
//! around the line being sung (Show Lyrics opens Now Playing with them); a card with the
//! next song (Open Queue shows Up Next); and Playback info.  The playback bar's Now Playing
//! View button hides and shows it (kept for the session).  Now Playing, the full-screen
//! player and everything else stay where they are in the other layouts.

use egui::{pos2, vec2, Align, Align2, CornerRadius, Layout, Rect, RichText, Sense, Ui};
use realhires::i18n::tr_name;
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{Page, Player, ShownLyrics};

/// The panel's width.
pub const WIDTH: f32 = 300.0;
/// The narrowest window that shows it (the page keeps room for its content).
pub const MIN_WINDOW: f32 = 900.0;

/// The panel's state (`Player::now_panel`).
#[derive(Default)]
pub struct NowPanel {
    /// hidden with its button (shown again with it); for the session
    pub hidden: bool,
    /// where it was drawn last
    pub rect: Option<Rect>,
    /// where its parts were drawn last (tests): "source", "full_screen", "hide", "cover",
    /// "title", "like", "lyrics", "queue", "info"
    pub hits: Vec<(&'static str, Rect)>,
}

impl NowPanel {
    #[cfg(test)]
    pub fn hit(&self, key: &str) -> Option<Rect> {
        self.hits.iter().find(|(k, _)| *k == key).map(|(_, r)| *r)
    }
}

/// A card of the panel: a rounded box with a title.
fn card(ui: &mut Ui, pal: &Palette, title: &str, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(pal.lcd).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).font(look::title(14.0)).color(pal.text));
        ui.add_space(6.0);
        add(ui);
    });
    ui.add_space(10.0);
}

impl Player {
    /// Whether the Now Playing view is shown at the right of the page (the Mainstream
    /// layout, a song loaded, not hidden, a window wide enough).
    pub fn now_panel_shown(&self, ctx: &egui::Context) -> bool {
        self.state.layout.mainstream() && !self.now_panel.hidden && self.now.is_some() && ctx.content_rect().width() >= MIN_WINDOW
    }

    /// The playback bar's Now Playing View button (Mainstream).
    pub fn toggle_now_panel(&mut self) {
        self.now_panel.hidden = !self.now_panel.hidden;
    }

    /// The Now Playing view (in its panel).
    pub fn now_panel_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut hits: Vec<(&'static str, Rect)> = vec![];
        let Some(path) = self.now.as_ref().map(|n| n.path.clone()) else { return };
        let track = self.lib.track(&path).cloned().unwrap_or_else(|| realhires::musiclib::Track { path: path.clone(), ..Default::default() });
        let width = ui.available_width();
        // the top: where it plays from, Full screen and Hide
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let r = icons::button(ui, Icon::Close, 26.0, false, true, tr!("Hide the Now Playing view"));
                hits.push(("hide", r.rect));
                if r.clicked() {
                    self.now_panel.hidden = true;
                }
                let r = icons::button(ui, Icon::FullScreen, 26.0, false, true, tr!("Full screen"));
                hits.push(("full_screen", r.rect));
                if r.clicked() {
                    self.toggle_full_screen();
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let name = if self.queue_name.is_empty() { tr!("Now Playing").to_string() } else { crate::player::shown_queue_name(&self.queue_name) };
                    let g = crate::pages::elided(ui, &name, look::title(15.0), pal.text, ui.available_width());
                    let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::click());
                    ui.painter().galley(rect.min, g, pal.text);
                    hits.push(("source", rect));
                    if let Some(page) = self.queue_page.clone() {
                        if resp.hovered() {
                            crate::pages::link_hover(ui, ui.painter(), rect, pal.text);
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Playing from")).clicked() {
                            self.go(page);
                        }
                    }
                });
            });
        });
        ui.add_space(8.0);
        egui::ScrollArea::vertical().id_salt("now-panel").auto_shrink([false, false]).show(ui, |ui| {
            let side = (width - 4.0).max(80.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
            let key = track.song().album_key();
            let paths: Vec<String> = self.lib.album_of(&path).map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.clone()]);
            let tex = self.covers.get_large(&key, &paths);
            crate::player::cover(ui.painter(), rect, tex.as_ref(), &track.display_album(), 10);
            hits.push(("cover", rect));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr!("Cover…")).clicked() {
                self.open_cover_window(&path);
            }
            ui.add_space(10.0);
            // the title (its album), the artists (each their page) and Like
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let liked = self.state.is_liked(&path);
                    let heart = if liked { Icon::HeartFilled } else { Icon::Heart };
                    let r = icons::button(ui, heart, 28.0, liked, true, if liked { tr!("Unlike") } else { tr!("Like") });
                    hits.push(("like", r.rect));
                    if r.clicked() {
                        self.toggle_like(&path);
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        let room = ui.available_width();
                        let g = crate::pages::elided(ui, &track.display_title(), look::title(20.0), pal.text, room);
                        let (r, resp) = ui.allocate_exact_size(g.size(), Sense::click());
                        ui.painter().galley(r.min, g, pal.text);
                        hits.push(("title", r));
                        let album = self.lib.album_of(&path).map(|a| a.key.clone());
                        if let Some(key) = album {
                            if resp.hovered() {
                                crate::pages::link_hover(ui, ui.painter(), r, pal.text);
                            }
                            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                self.go(Page::Album(key));
                            }
                        }
                        let artists = self.lib.artists_of(&track);
                        let pieces = crate::pages::artist_pieces(ui, look::text(14.0), pal.secondary, &artists, room);
                        let total: f32 = pieces.iter().map(|(g, _)| g.size().x).sum();
                        let h = pieces.iter().map(|(g, _)| g.size().y).fold(16.0, f32::max);
                        let (r, _) = ui.allocate_exact_size(vec2(room, h), Sense::hover());
                        let p = ui.painter().clone();
                        let (_, clicked) =
                            crate::pages::paint_links(ui, &p, pieces, pos2(r.left() + total / 2.0, r.center().y), pal.secondary, ui.scope_id().with("np-panel-artists"));
                        if let Some(crate::pages::Link::Artist(name)) = clicked {
                            self.open_artist(&name);
                        }
                    });
                });
            });
            ui.add_space(12.0);
            // the lyrics around the line being sung
            let lyrics = self.lyrics_of_now();
            let lines: Vec<(String, bool)> = match &lyrics {
                Some(ShownLyrics::Synced(lines)) => {
                    let ms = (self.engine.position().unwrap_or(0.0) * 1000.0) as u32;
                    let at = lines.iter().rposition(|(t, _)| *t <= ms);
                    let from = at.unwrap_or(0);
                    lines.iter().enumerate().skip(from).filter(|(_, (_, l))| !l.trim().is_empty()).take(4).map(|(i, (_, l))| (l.clone(), Some(i) == at)).collect()
                }
                Some(ShownLyrics::Plain(text)) => text.lines().filter(|l| !l.trim().is_empty()).take(4).map(|l| (l.to_string(), false)).collect(),
                _ => vec![],
            };
            if !lines.is_empty() {
                let top = ui.cursor().top();
                card(ui, pal, tr!("Lyrics"), |ui| {
                    for (line, now) in &lines {
                        let color = if *now { pal.text } else { pal.secondary };
                        ui.add(egui::Label::new(RichText::new(line).font(look::title(15.0)).color(color)).wrap());
                    }
                    ui.add_space(4.0);
                    if ui.button(tr!("Show Lyrics")).clicked() {
                        self.show_np_lyrics();
                        self.go(Page::NowPlaying);
                    }
                });
                hits.push(("lyrics", Rect::from_min_max(pos2(ui.max_rect().left(), top), pos2(ui.max_rect().right(), ui.cursor().top()))));
            }
            // the next song
            let next = self.queue.as_ref().and_then(|q| q.up_next(1).into_iter().next());
            let top = ui.cursor().top();
            card(ui, pal, tr!("Next in Queue"), |ui| {
                match &next {
                    Some(n) => {
                        let t = self.lib.track(n).cloned();
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                            if let Some(t) = &t {
                                let paths = self.lib.album_of(n).map(|a| a.tracks.iter().take(4).map(|x| x.path.clone()).collect()).unwrap_or_else(|| vec![n.clone()]);
                                let tex = self.covers.get(&t.song().album_key(), &paths);
                                crate::player::cover(ui.painter(), r, tex.as_ref(), &t.display_album(), 6);
                            }
                            ui.vertical(|ui| {
                                let title = t.as_ref().map(|t| t.display_title()).unwrap_or_else(|| n.clone());
                                let artist = t.as_ref().map(|t| tr_name(&t.display_artist()).to_string()).unwrap_or_default();
                                let room = ui.available_width();
                                let g = crate::pages::elided(ui, &title, look::text(14.0), pal.text, room);
                                ui.label(g);
                                let g = crate::pages::elided(ui, &artist, look::text(12.5), pal.secondary, room);
                                ui.label(g);
                            });
                        });
                    }
                    None => {
                        ui.label(RichText::new(tr!("Nothing comes after this song.")).color(pal.secondary));
                    }
                }
                ui.add_space(4.0);
                if ui.button(tr!("Open Queue")).clicked() {
                    self.show_up_next = true;
                }
            });
            hits.push(("queue", Rect::from_min_max(pos2(ui.max_rect().left(), top), pos2(ui.max_rect().right(), ui.cursor().top()))));
            let r = ui.button(tr!("Playback info"));
            hits.push(("info", r.rect));
            if r.clicked() {
                self.open_info();
            }
        });
        self.now_panel.hits = hits;
    }
}

/// The text in the middle of an empty panel (unused while nothing plays: the panel is hidden).
#[allow(dead_code)]
fn centred(ui: &mut Ui, pal: &Palette, text: &str) {
    let r = ui.max_rect();
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, look::text(14.0), pal.secondary);
}
