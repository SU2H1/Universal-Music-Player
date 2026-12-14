//! 2.11 (issue #13 item 16, `docs/player-spec.md` "16."; the user's themes of 2026-12-09):
//! the full-screen player, in every layout.
//!
//! A button on the playback bar and one at the top right of Now Playing open it (the window
//! goes full screen); Esc, the same buttons' twin at its top right, or a link leaves it.
//! The cover is large in the middle over the page's background (`background()`), and:
//!
//! * top left: "Playing from" and the album or playlist playing, a link to its page
//!   (`Player::queue_page`, worked out when the queue is made: `queue_source()`);
//! * bottom left: the song's title (a link to its album) and its artists (each a link);
//! * bottom centre: Shuffle, Previous, Play/Pause, Next, Repeat and the position bar;
//! * bottom right: Up Next (the queue at the right), the lyrics (a microphone: the jacket
//!   and the lyrics side by side, 2.34, or with Lyrics only or a narrow window the lyrics
//!   alone, centred; Up Next is hidden until it is pressed again; greyed out for a song
//!   without lyrics), Playback info and the volume;
//! * a click on the cover opens the Cover window (inspect or change it), over this view;
//!   2.31 (item 33): the cover is Now Playing's jacket, which turns over to the album's
//!   songs with a sideways drag or scroll, or ← / → while the pointer is over it.
//!
//! Every other page stays one click away: any link (or Show album, a genre in Playback
//! info) leaves full screen and shows its page.

use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, Rect, Response, Sense, Ui};
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{Page, Player, ShownLyrics};

/// The full-screen player's state (`Player::full_screen`).
#[derive(Default)]
pub struct FullScreen {
    /// the lyrics fill the middle (the microphone)
    pub lyrics: bool,
    /// the queue at the right
    pub up_next: bool,
    /// the page shown when full screen began: another page (a link, Show album) leaves it
    pub page: Option<Page>,
    /// the window was seen in full screen: when the system takes it out, this view goes too
    pub os_seen: bool,
    /// where things were drawn last (tests)
    pub hits: FsHits,
    /// 2.11: the jacket's gradient drawn last (top, bottom), in the Ethical layout
    pub backdrop: Option<(Color32, Color32)>,
    /// 2.34: the middle was wide enough for the jacket and the lyrics side by side last time
    /// (then the lyrics' Lyrics only button is shown, `Player::lyrics_wide`)
    pub side_room: bool,
}

/// 2.34: the narrowest middle that holds the jacket and the lyrics side by side.
pub const SIDE_BY_SIDE_MIN: f32 = 760.0;

/// Where the full-screen player drew its parts last (tests click them).
#[derive(Default, Clone, Debug)]
pub struct FsHits {
    pub source: Option<Rect>,
    pub title: Option<Rect>,
    pub artists: Vec<(Rect, crate::pages::Link)>,
    pub cover: Option<Rect>,
    pub lyrics: Option<Rect>,
    pub up_next_panel: Option<Rect>,
    /// "exit", "up_next", "lyrics", "info"
    pub buttons: Vec<(&'static str, Rect)>,
    pub seek: Option<Rect>,
    pub transport: Option<Rect>,
}

impl FsHits {
    #[cfg(test)]
    pub fn button(&self, name: &str) -> Option<Rect> {
        self.buttons.iter().find(|(n, _)| *n == name).map(|(_, r)| *r)
    }
}

/// Where the buttons that open the full-screen player were drawn last (tests).
#[derive(Default, Clone, Debug)]
pub struct FsButtons {
    pub bar: Option<Rect>,
    pub now_playing: Option<Rect>,
    /// 2.28: the playback bar's Now Playing View (the Mainstream layout)
    pub now_panel: Option<Rect>,
}

/// An icon button drawn at `rect` without taking room in the layout (as `icons::button()`).
pub fn icon_at(ui: &mut Ui, rect: Rect, icon: Icon, active: bool, enabled: bool, tip: &str, id: &str) -> Response {
    let resp = ui.interact(rect, ui.scope_id().with(("icon-at", id)), if enabled { Sense::click() } else { Sense::hover() });
    let pal = look::current(ui.ctx());
    if enabled && resp.hovered() {
        ui.painter().circle_filled(rect.center(), rect.width() * 0.5, pal.hover);
    }
    let color = if !enabled {
        pal.disabled
    } else if active {
        pal.accent
    } else {
        pal.text
    };
    icons::paint(ui.painter(), rect.shrink(rect.width() * 0.12), icon, color);
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}

/// A line of text that is a link: hovered, it is underlined and the pointer is a hand.
fn link_text(ui: &mut Ui, pos: egui::Pos2, text: &str, font: egui::FontId, color: Color32, width: f32, id: &str) -> (Rect, bool) {
    let g = crate::pages::elided(ui, text, font, color, width);
    let rect = Rect::from_min_size(pos, g.size());
    ui.painter().galley(rect.min, g, color);
    let resp = ui.interact(rect, ui.scope_id().with(("fs-link", id)), Sense::click());
    if resp.hovered() {
        crate::pages::link_hover(ui, ui.painter(), rect, color);
    }
    (rect, resp.clicked())
}

impl Player {
    /// The full-screen player's background: the page's background, or in the Ethical layout
    /// (2.11) the bottom of the jacket's gradient once its colour is known.
    pub fn full_screen_background(&self, pal: &Palette) -> Color32 {
        self.full_screen_backdrop(pal).map(|(_, bottom)| bottom).unwrap_or(pal.bg)
    }

    /// 2.11, the Ethical layout: the full-screen background "similar to jacket color", a
    /// gradient (top, bottom) from the colour of the playing song's cover, dark for a dark
    /// theme and light for a light one (`jacketcolour::backdrop()`); None in the other
    /// layouts, with nothing playing, or before the cover's colour is known.
    pub(crate) fn full_screen_backdrop(&self, pal: &Palette) -> Option<(Color32, Color32)> {
        if !self.state.layout.ethical() {
            return None;
        }
        let path = &self.now.as_ref()?.path;
        let key = self.lib.track(path)?.song().album_key();
        let colour = self.covers.colour(&key)?;
        let (top, bottom) = realhires::jacketcolour::backdrop(colour, pal.dark);
        let c = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        Some((c(top), c(bottom)))
    }

    /// Open or leave the full-screen player.
    pub fn toggle_full_screen(&mut self) {
        if self.full_screen.is_some() {
            self.leave_full_screen();
        } else {
            self.full_screen = Some(FullScreen { page: Some(self.page.clone()), ..Default::default() });
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        }
    }

    pub fn leave_full_screen(&mut self) {
        if self.full_screen.take().is_some() {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
    }

    /// The page the queue comes from, for the full-screen player's "Playing from": the page
    /// shown when it is the one named, else the album of its first song when the album has
    /// that name, else the playlist of that name, else the page shown.
    pub(crate) fn queue_source(&self, name: &str, first: &str) -> Option<Page> {
        let shown = crate::player::shown_queue_name(name);
        let here = !matches!(self.page, Page::NowPlaying | Page::Settings | Page::Quality | Page::Search);
        if here && self.page_label(&self.page) == shown {
            return Some(self.page.clone());
        }
        if let Some(a) = self.lib.album_of(first) {
            if a.title == name {
                return Some(Page::Album(a.key.clone()));
            }
        }
        if let Some(p) = self.state.playlists.iter().find(|p| p.name == name) {
            return Some(Page::Playlist(p.id.clone()));
        }
        here.then(|| self.page.clone())
    }

    /// Every frame, before anything is drawn: whether the full-screen player is still shown
    /// (another page was opened, or the system took the window out of full screen).
    pub(crate) fn full_screen_tick(&mut self, ctx: &egui::Context) {
        let os = ctx.input(|i| i.viewport().fullscreen);
        let page = self.page.clone();
        let Some(fs) = self.full_screen.as_mut() else { return };
        if os == Some(true) {
            fs.os_seen = true;
        }
        let left_by_os = fs.os_seen && os == Some(false);
        if fs.page.as_ref().is_some_and(|p| *p != page) || left_by_os {
            self.full_screen = None;
            if !left_by_os {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
        }
    }

    /// Leave full screen and show `page`.
    fn full_screen_go(&mut self, page: Page) {
        self.leave_full_screen();
        self.go(page);
    }

    /// The full-screen player's jacket in the square `r` of `block`; true when it left full
    /// screen for another page.
    #[allow(clippy::too_many_arguments)]
    fn fs_cover(&mut self, ui: &mut Ui, pal: &Palette, r: Rect, block: Rect, path: &str, t: &realhires::musiclib::Track, hits: &mut FsHits) -> bool {
        let key = t.song().album_key();
        let album = self.lib.album_of(path).cloned();
        let paths: Vec<String> = album.as_ref().map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.to_string()]);
        let tex = self.covers.get_large(&key, &paths);
        hits.cover = Some(r);
        // 2.31 (issue #13 item 33, the user's ask of 2026-12-12): the jacket of Now
        // Playing (`jacket.rs`), which turns over to the album's songs here too: a
        // sideways drag or scroll over its block, or ← / → with the pointer over it
        match self.np_jacket(ui, pal, r, block, tex.as_ref(), path, album.as_ref(), &t.display_album()) {
            // a click on the cover: the Cover window, as before
            crate::jacket::Action::OpenAlbum if self.jacket.shows == "cover" => self.open_cover_window(path),
            // the album's name on the back: its page
            crate::jacket::Action::OpenAlbum => {
                if let Some(a) = album {
                    self.full_screen_go(Page::Album(a.key));
                    return true;
                }
            }
            crate::jacket::Action::OpenArtist(name) => {
                self.leave_full_screen();
                self.open_artist(&name);
                return true;
            }
            crate::jacket::Action::Nothing => {}
        }
        if self.jacket.shows == "cover" {
            // (a widget that only hovers, above the cover's own: its tooltip)
            ui.interact(r, ui.scope_id().with("fs-cover-tip"), Sense::hover()).on_hover_text(tr!("Cover…"));
        }
        false
    }

    /// The full-screen player, filling the window.
    pub(crate) fn full_screen_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let area = ui.max_rect();
        // 2.11, the Ethical layout: the jacket's colour, fading downwards
        if let Some((top, bottom)) = self.full_screen_backdrop(pal) {
            let r = ui.ctx().content_rect();
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(r.left_top(), top);
            mesh.colored_vertex(r.right_top(), top);
            mesh.colored_vertex(r.right_bottom(), bottom);
            mesh.colored_vertex(r.left_bottom(), bottom);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(0, 2, 3);
            ui.painter().add(egui::Shape::mesh(mesh));
            if let Some(fs) = self.full_screen.as_mut() {
                fs.backdrop = Some((top, bottom));
            }
        } else if let Some(fs) = self.full_screen.as_mut() {
            fs.backdrop = None;
        }
        let (mut lyrics_on, mut up_next_on) = self.full_screen.as_ref().map(|f| (f.lyrics, f.up_next)).unwrap_or_default();
        let mut hits = FsHits::default();
        let now = self.now.as_ref().map(|n| (n.path.clone(), n.active));
        let track = now.as_ref().map(|(p, _)| self.lib.track(p).cloned().unwrap_or_else(|| realhires::musiclib::Track { path: p.clone(), ..Default::default() }));
        let lyrics = if now.is_some() { self.lyrics_of_now() } else { None };
        let has_lyrics = matches!(lyrics, Some(ShownLyrics::Synced(_)) | Some(ShownLyrics::Plain(_)));
        let lyrics_shown = lyrics_on && has_lyrics;
        let margin = 36.0;

        // ---- top left: where it plays from ----
        if now.is_some() && !self.queue_name.is_empty() {
            let at = area.left_top() + vec2(margin, 26.0);
            ui.painter().text(at, Align2::LEFT_TOP, tr!("Playing from"), look::text(12.0), pal.secondary);
            let name = crate::player::shown_queue_name(&self.queue_name);
            let width = area.width() * 0.5;
            let pos = at + vec2(0.0, 18.0);
            if let Some(page) = self.queue_page.clone() {
                let (r, clicked) = link_text(ui, pos, &name, look::title(18.0), pal.text, width, "source");
                hits.source = Some(r);
                if clicked {
                    self.full_screen_go(page);
                    return;
                }
            } else {
                let g = crate::pages::elided(ui, &name, look::title(18.0), pal.text, width);
                hits.source = Some(Rect::from_min_size(pos, g.size()));
                ui.painter().galley(pos, g, pal.text);
            }
        }
        // ---- top right: leave ----
        let exit = Rect::from_min_size(pos2(area.right() - margin - 32.0, area.top() + 24.0), vec2(32.0, 32.0));
        let resp = icon_at(ui, exit, Icon::ExitFullScreen, false, true, tr!("Leave full screen (Esc)"), "fs-exit");
        hits.buttons.push(("exit", exit));
        if resp.clicked() {
            self.leave_full_screen();
            return;
        }

        // ---- the middle: the cover, the lyrics, the queue ----
        let middle = Rect::from_min_max(pos2(area.left() + margin, area.top() + 96.0), pos2(area.right() - margin, area.bottom() - 156.0));
        let mut stage = middle;
        if up_next_on && !lyrics_shown && middle.width() > 700.0 {
            let panel = Rect::from_min_max(pos2(middle.right() - 340.0, middle.top()), middle.max);
            stage = Rect::from_min_max(middle.min, pos2(panel.left() - 24.0, middle.bottom()));
            ui.painter().rect_filled(panel, CornerRadius::same(12), pal.sidebar);
            hits.up_next_panel = Some(panel);
            ui.scope_builder(egui::UiBuilder::new().max_rect(panel.shrink(14.0)).id_salt("fs-up-next"), |ui| {
                self.up_next(ui, pal);
            });
        }
        // 2.34 (the user's report of 2026-12-14: "you can't have both lyrics and jacket"):
        // with the lyrics on and room for both, the jacket and the lyrics side by side, the
        // current line level with the jacket's centre (the jacket on the right when the layout
        // puts Now Playing's cover there); Lyrics only, or a narrow window, the lyrics alone
        let side_room = stage.width() >= SIDE_BY_SIDE_MIN;
        if let Some(fs) = self.full_screen.as_mut() {
            fs.side_room = side_room;
        }
        match (&now, &track) {
            (Some((path, _)), Some(t)) if lyrics_shown && side_room && !self.lyrics_wide => {
                let gap = 56.0;
                let half = (stage.width() - gap) / 2.0;
                let (cover_half, lyrics_half) = if self.cover_right() {
                    (Rect::from_min_max(pos2(stage.right() - half, stage.top()), stage.max), Rect::from_min_max(stage.min, pos2(stage.left() + half, stage.bottom())))
                } else {
                    (Rect::from_min_max(stage.min, pos2(stage.left() + half, stage.bottom())), Rect::from_min_max(pos2(stage.right() - half, stage.top()), stage.max))
                };
                let side = cover_half.width().min(cover_half.height()).max(80.0);
                let r = Rect::from_center_size(cover_half.center(), vec2(side, side));
                let (path, t) = (path.clone(), t.clone());
                if self.fs_cover(ui, pal, r, cover_half, &path, &t, &mut hits) {
                    return;
                }
                let lr = Rect::from_min_max(lyrics_half.min, pos2(lyrics_half.left() + lyrics_half.width().min(640.0), lyrics_half.bottom()));
                hits.lyrics = Some(lr);
                // np_lyrics() keeps the current line level with this cover's centre
                self.np_hits.cover = Some(r);
                ui.scope_builder(egui::UiBuilder::new().max_rect(lr).id_salt("fs-lyrics"), |ui| {
                    self.np_lyrics(ui, pal, &path, lyrics.clone(), false, true);
                });
            }
            (Some((path, _)), Some(_)) if lyrics_shown => {
                let w = stage.width().min(820.0);
                let r = Rect::from_center_size(stage.center(), vec2(w, stage.height()));
                hits.lyrics = Some(r);
                let path = path.clone();
                ui.scope_builder(egui::UiBuilder::new().max_rect(r).id_salt("fs-lyrics"), |ui| {
                    self.np_lyrics(ui, pal, &path, lyrics.clone(), true, true);
                });
            }
            (Some((path, _)), Some(t)) => {
                let side = stage.width().min(stage.height()).max(80.0);
                let r = Rect::from_center_size(stage.center(), vec2(side, side));
                let (path, t) = (path.clone(), t.clone());
                if self.fs_cover(ui, pal, r, stage, &path, &t, &mut hits) {
                    return;
                }
            }
            _ => {
                ui.painter().text(stage.center(), Align2::CENTER_CENTER, tr!("Nothing is playing"), look::title(20.0), pal.secondary);
            }
        }

        // ---- the bottom: the song, the controls, the rest ----
        let row_y = area.bottom() - 92.0;
        let bar_w = (area.width() * 0.42).clamp(280.0, 640.0);
        let bar = Rect::from_center_size(pos2(area.center().x, area.bottom() - 44.0), vec2(bar_w, 4.0));
        if let (Some((_, active)), Some(t)) = (&now, &track) {
            let p = ui.painter().clone();
            self.position_bar(ui, &p, pal, bar, ui.scope_id().with("fs-seek"), t.duration, *active, 12.0);
            hits.seek = Some(bar);
        }
        let transport = Rect::from_center_size(pos2(area.center().x, row_y), vec2(264.0, 56.0));
        hits.transport = Some(transport);
        ui.scope_builder(egui::UiBuilder::new().max_rect(transport).layout(egui::Layout::left_to_right(Align::Center)).id_salt("fs-transport"), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            self.transport_buttons(ui, 1.2);
        });
        // bottom left: the title (its album) and the artists (each their page)
        if let (Some((path, _)), Some(t)) = (&now, &track) {
            let room = (bar.left() - 70.0 - area.left() - margin).max(120.0);
            let pos = pos2(area.left() + margin, row_y - 30.0);
            let title = t.display_title();
            if self.lib.album_of(path).is_some() {
                let (r, clicked) = link_text(ui, pos, &title, look::title(22.0), pal.text, room, "title");
                hits.title = Some(r);
                if clicked {
                    if let Some(key) = self.lib.album_of(path).map(|a| a.key.clone()) {
                        self.full_screen_go(Page::Album(key));
                        return;
                    }
                }
            } else {
                let g = crate::pages::elided(ui, &title, look::title(22.0), pal.text, room);
                hits.title = Some(Rect::from_min_size(pos, g.size()));
                ui.painter().galley(pos, g, pal.text);
            }
            let artists = self.lib.artists_of(t);
            let pieces = crate::pages::artist_pieces(ui, look::text(15.0), pal.secondary, &artists, room);
            let total: f32 = pieces.iter().map(|(g, _)| g.size().x).sum();
            let centre = pos2(area.left() + margin + total / 2.0, row_y + 16.0);
            let p = ui.painter().clone();
            let (rects, clicked) = crate::pages::paint_links(ui, &p, pieces, centre, pal.secondary, ui.scope_id().with("fs-artists"));
            hits.artists = rects;
            if let Some(crate::pages::Link::Artist(name)) = clicked {
                self.leave_full_screen();
                self.open_artist(&name);
                return;
            }
        }
        // bottom right, from the right: the volume, Playback info, the lyrics, Up Next
        let right = Rect::from_min_max(pos2(bar.right() + 70.0, row_y - 20.0), pos2(area.right() - margin, row_y + 20.0));
        let has = now.is_some();
        ui.scope_builder(egui::UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(Align::Center)).id_salt("fs-right"), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            self.volume_controls(ui, 110.0);
            // 2.13 (item 10, batch 2): play on a network player
            self.play_on_button(ui, pal, 32.0);
            ui.add_space(8.0);
            let info = icons::button(ui, Icon::Info, 32.0, self.info.is_some(), has, tr!("Playback info"));
            hits.buttons.push(("info", info.rect));
            if info.clicked() {
                self.open_info();
            }
            let tip = if has_lyrics { tr!("Lyrics") } else { tr!("This song has no lyrics") };
            let mic = icons::button(ui, Icon::Microphone, 32.0, lyrics_shown, has_lyrics, tip);
            hits.buttons.push(("lyrics", mic.rect));
            if mic.clicked() {
                lyrics_on = !lyrics_on;
            }
            if !lyrics_shown {
                let q = icons::button(ui, Icon::UpNext, 32.0, up_next_on, true, tr!("Up Next"));
                hits.buttons.push(("up_next", q.rect));
                if q.clicked() {
                    up_next_on = !up_next_on;
                }
            }
        });
        if let Some(fs) = self.full_screen.as_mut() {
            fs.lyrics = lyrics_on;
            fs.up_next = up_next_on;
            fs.hits = hits;
        }
    }
}
