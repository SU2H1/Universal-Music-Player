//! 2.11 (issue #13 item 16, `docs/player-spec.md` "16."; the user's themes of 2026-12-09):
//! the full-screen player, in every layout.
//!
//! A button on the playback bar and one at the top right of Now Playing open it (the window
//! goes full screen); Esc, the same buttons' twin at its top right, or a link leaves it.
//! The cover is large in the middle over the page's background (`background()`), and:
//!
//! * top left: "Playing from" and the album or playlist playing, a link to its page
//!   (`Player::queue_page`, worked out when the queue is made: `queue_source()`; on a phone
//!   since Android 1.3.0 in the middle of the foot, between Play On and Up Next);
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
    /// a phone held upright: where the cover lies across the top of the screen (`phoneplayer::backdrop()`)
    pub seamless: Option<Rect>,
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
pub(crate) fn link_text(ui: &mut Ui, pos: egui::Pos2, text: &str, font: egui::FontId, color: Color32, width: f32, id: &str) -> (Rect, bool) {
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
    /// The song's title and, under it, "artist - album" on a phone's full-screen player (APK 1.2,
    /// the user's ask of 2026-12-14, another app's player as a layout idea only): each artist a
    /// link to their page, the album (and the title) to the album's page; a line too long for
    /// `room` moves from right to left (`marquee.rs`). `title_at`: the title's top left corner;
    /// `line_y`: the middle height of the second line. Returns where the title shows, the
    /// artists' links and the link tapped (`Link::Album` for the title or the album).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn phone_song_lines(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        path: &str,
        t: &realhires::musiclib::Track,
        title_at: egui::Pos2,
        line_y: f32,
        room: f32,
        fonts: (egui::FontId, egui::FontId),
    ) -> (Rect, Vec<(Rect, crate::pages::Link)>, Option<crate::pages::Link>) {
        use crate::pages::Link;
        let (title_font, line_font) = fonts;
        let has_album = self.lib.album_of(path).is_some();
        let album_link = has_album.then_some(Link::Album);
        let title = realhires::i18n::tr_name(&t.display_title()).to_string();
        let layout = |text: &str, font: &egui::FontId, colour: Color32| ui.ctx().fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.clone(), colour));
        let g = layout(&title, &title_font, pal.text);
        let centre = pos2(title_at.x, title_at.y + g.size().y / 2.0);
        let full = vec![(g, album_link.clone())];
        let short = || vec![(crate::pages::elided(ui, &title, title_font.clone(), pal.text, room), album_link.clone())];
        let (title_rect, _, title_tap) = crate::marquee::line(ui, full, short, centre, room, pal.text, ui.scope_id().with("fs-title-line"));
        // "artist, artist - album"
        let artists = self.lib.artists_of(t);
        let album = realhires::i18n::tr_name(&t.display_album()).to_string();
        let colour = pal.secondary;
        let mut full = crate::pages::artist_pieces(ui, line_font.clone(), colour, &artists, f32::INFINITY);
        let with_album = !album.is_empty();
        if with_album {
            full.push((layout(" - ", &line_font, colour), None));
            full.push((layout(&album, &line_font, colour), album_link.clone()));
        }
        let short = || {
            // cut short (animations off): the artists first, then as much of the album as fits
            let (dash, whole) = (layout(" - ", &line_font, colour), layout(&album, &line_font, colour));
            let names: f32 = crate::pages::artist_pieces(ui, line_font.clone(), colour, &artists, f32::INFINITY).iter().map(|(g, _)| g.size().x).sum();
            let for_names = if with_album { names.min(room * 0.55).max(room - dash.size().x - whole.size().x) } else { room };
            let mut v = crate::pages::artist_pieces(ui, line_font.clone(), colour, &artists, for_names.min(room));
            let used: f32 = v.iter().map(|(g, _)| g.size().x).sum();
            let left = room - used - dash.size().x;
            if with_album && left > 24.0 {
                v.push((dash, None));
                v.push((crate::pages::elided(ui, &album, line_font.clone(), colour, left), album_link.clone()));
            }
            v
        };
        let (_, rects, line_tap) = crate::marquee::line(ui, full, short, pos2(title_at.x, line_y), room, colour, ui.scope_id().with("fs-artist-line"));
        let artist_rects = rects.into_iter().filter(|(_, l)| matches!(l, Link::Artist(_))).collect();
        (title_rect, artist_rects, title_tap.or(line_tap))
    }

    /// Whether the songs play from an album's page (APK 1.2): a phone's full-screen player then
    /// leaves "Playing from" out, as the album is under the song's title (the user's word of
    /// 2026-12-14: "why is the album name on top").
    pub(crate) fn playing_from_album(&self) -> bool {
        matches!(self.queue_page, Some(Page::Album(_)))
    }

    /// Android 1.3.0: "Playing from" and the queue's name in the middle of the phone player's
    /// foot (`foot`, between Play On and Up Next), the name moving from right to left when it is
    /// too long (`marquee.rs`); the page to open when it was tapped.
    fn phone_playing_from(&mut self, ui: &mut Ui, pal: &Palette, foot: Rect, hits: &mut FsHits) -> Option<Page> {
        let name = crate::player::shown_queue_name(&self.queue_name);
        // (clear of the two buttons at the foot's ends, 40 points each)
        let room = (foot.width() - 2.0 * 52.0).max(60.0);
        let caption = ui.painter().text(pos2(foot.center().x, foot.center().y - 2.0), Align2::CENTER_BOTTOM, tr!("Playing from"), look::text(11.5), pal.secondary);
        let font = look::title(14.5);
        let g = ui.ctx().fonts_mut(|f| f.layout_no_wrap(name.clone(), font.clone(), pal.text));
        let left = foot.center().x - g.size().x.min(room) / 2.0;
        let mid = foot.center().y + 1.0 + g.size().y / 2.0;
        let short = || vec![(crate::pages::elided(ui, &name, font.clone(), pal.text, room), None)];
        let (line, _, _) = crate::marquee::line(ui, vec![(g, None)], short, pos2(left, mid), room, pal.text, ui.scope_id().with("fs-source-line"));
        let r = line.union(caption);
        hits.source = Some(r);
        let page = self.queue_page.clone()?;
        let resp = ui.interact(r.expand2(vec2(8.0, 4.0)), ui.scope_id().with("fs-source"), Sense::click());
        resp.clicked().then_some(page)
    }

    /// The full-screen player's background: the page's background, or in the Ethical layout
    /// (2.11) the bottom of the jacket's gradient once its colour is known.
    pub fn full_screen_background(&self, pal: &Palette) -> Color32 {
        self.full_screen_backdrop(pal).map(|(_, bottom)| bottom).unwrap_or(pal.bg)
    }

    /// 2.11, the Ethical layout: the full-screen background "similar to jacket color", a
    /// gradient (top, bottom) from the colour of the playing song's cover, dark for a dark
    /// theme and light for a light one (`jacketcolour::backdrop()`); None in the other
    /// layouts, with nothing playing, or before the cover's colour is known.
    /// APK 1.2: the large cover of the song `path` (asked for when missing) and the player's
    /// colours for it (`jacketcolour::backdrop()`), for the picture coming in while a finger
    /// slides the full-screen player's picture.
    pub(crate) fn cover_and_tint(&mut self, path: &str, pal: &Palette) -> (Option<egui::TextureHandle>, Option<(Color32, Color32)>) {
        let track = self.lib.track(path).cloned().unwrap_or_else(|| realhires::musiclib::Track { path: path.to_string(), ..Default::default() });
        let key = track.song().album_key();
        let paths: Vec<String> = self.lib.album_of(path).map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.to_string()]);
        let tex = self.covers.get_large(&key, &paths);
        let tint = self.covers.colour(&key).map(|c| {
            let ([r1, g1, b1], [r2, g2, b2]) = realhires::jacketcolour::backdrop(c, pal.dark);
            (Color32::from_rgb(r1, g1, b1), Color32::from_rgb(r2, g2, b2))
        });
        (tex, tint)
    }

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
    pub(crate) fn full_screen_go(&mut self, page: Page) {
        self.leave_full_screen();
        self.go(page);
    }

    /// The full-screen player's jacket in the square `r` of `block` (2.53: or the song's music
    /// video in the whole of it); true when it left full screen for another page.
    #[allow(clippy::too_many_arguments)]
    fn fs_cover(&mut self, ui: &mut Ui, pal: &Palette, r: Rect, block: Rect, path: &str, t: &realhires::musiclib::Track, hits: &mut FsHits) -> bool {
        // 2.53: the song's music video in its place
        if self.video_in_cover(path) {
            hits.cover = Some(self.video_in_place(ui, pal, block));
            return false;
        }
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
        // (the jacket's back lists its songs here each frame, as Now Playing does)
        self.np_hits.album_songs.clear();
        // issue #13 item 9: a phone's player, one part under the other
        if crate::phone::is_phone(ui.ctx()) {
            // APK 1.1: the Mainstream layout's own player, held upright (`phonemainplayer.rs`)
            let r = ui.max_rect();
            if self.main_phone() && r.height() >= r.width() * 1.15 {
                self.full_screen_main_ui(ui, pal);
            } else {
                self.full_screen_phone_ui(ui, pal);
            }
            return;
        }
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

        // 2.41: the mini player, left of it (opening it leaves full screen)
        let mini = exit.translate(vec2(-40.0, 0.0));
        hits.buttons.push(("mini", mini));
        if icon_at(ui, mini, Icon::MiniPlayer, self.mini.open, true, tr!("Mini player"), "fs-mini-player").clicked() {
            self.toggle_mini();
            if self.mini.open {
                self.leave_full_screen();
                return;
            }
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
                self.np_hits.cover = hits.cover;
                ui.scope_builder(egui::UiBuilder::new().max_rect(lr).id_salt("fs-lyrics"), |ui| {
                    self.np_lyrics(ui, pal, &path, lyrics.clone(), false, true);
                });
            }
            (Some((path, _)), Some(_)) if lyrics_shown && !self.video_in_cover(path) => {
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

    /// Issue #13 item 9: the full-screen player on a phone held upright, one part under the
    /// other: ⌄ (back to the page) and where it plays from; the cover (or the lyrics, or Up Next);
    /// the song and its artists with Like and the song's menu; the position; Shuffle, Previous,
    /// Play/Pause, Next and Repeat; then the lyrics, Up Next, Playback info, playing on a network
    /// player, the equalizer and the volume. Every control of the desktop's playback bar is here.
    fn full_screen_phone_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let area = ui.max_rect();
        self.phone.hits.clear();
        let (mut lyrics_on, mut up_next_on) = self.full_screen.as_ref().map(|f| (f.lyrics, f.up_next)).unwrap_or_default();
        // Android's back gesture: an open menu first, then Playback info's card, then the lyrics or Up Next
        // (back to the cover), then the player itself (a window open over it takes the gesture)
        if ui.ctx().input(|i| i.key_pressed(egui::Key::BrowserBack)) && self.folder_browser.is_none() {
            if egui::Popup::is_any_open(ui.ctx()) {
                egui::Popup::close_all(ui.ctx());
            } else if self.info.is_some() {
                self.info = None; // Playback info (its card, or all of it)
            } else if lyrics_on || up_next_on {
                lyrics_on = false;
                up_next_on = false;
            } else {
                self.leave_full_screen();
                return;
            }
        }
        let mut hits = FsHits::default();
        let now = self.now.as_ref().map(|n| (n.path.clone(), n.active));
        let track = now.as_ref().map(|(p, _)| self.lib.track(p).cloned().unwrap_or_else(|| realhires::musiclib::Track { path: p.clone(), ..Default::default() }));
        let lyrics = if now.is_some() { self.lyrics_of_now() } else { None };
        let has_lyrics = matches!(lyrics, Some(ShownLyrics::Synced(_)) | Some(ShownLyrics::Plain(_)));
        let lyrics_shown = lyrics_on && has_lyrics;
        let m = 20.0;
        // landscape (the user's ask of 2026-12-13: the full-screen player in portrait and
        // landscape): the cover, the lyrics or Up Next in a square on the left, everything else
        // in a column on its right; in portrait the column is the whole screen
        let landscape = area.width() > area.height() * 1.15;
        let side_stage = landscape.then(|| {
            let side = (area.height() - 2.0 * m).min(area.width() * 0.5).max(80.0);
            Rect::from_min_size(pos2(area.left() + m, area.center().y - side / 2.0), vec2(side, side))
        });
        let col = match side_stage {
            Some(st) => Rect::from_min_max(pos2(st.right(), area.top()), area.max),
            None => area,
        };
        // ---- the foot first, from the bottom up (the user's asks of 2026-12-13, `phoneplayer.rs`):
        // Play On, the quality and the queue; Previous, Play and Next; the position; the row of
        // +, the sleep timer, Shuffle and Repeat; the song
        let foot = Rect::from_min_max(pos2(col.left() + m, col.bottom() - 58.0), pos2(col.right() - m, col.bottom() - 12.0));
        // Android 1.3.0 (the user's ask of 2026-12-15, "Implement this to default"): by default one
        // row of Previous, the song's waveform with Play and the times, and Next takes the place of
        // the position bar and the row under it (`phonewave.rs`); Layout's Thin bar keeps them
        let thin = self.state.layout.thin_seek_bar();
        // Android 1.3.1 (the user's report of 2026-12-15, "A lot of dead space on top, and since
        // it's squeezed in, use the space"): held upright on a tall phone, the room between the
        // picture (`SEAMLESS_MAX` times the screen's width tall at most, or the square jacket) and
        // the song stayed empty while the rows under it sat close together; that room is shared
        // out between the rows (`spread_rows()`), so the song starts where the picture ends
        let square_cover = self.state.layout.square_cover();
        let spare = if side_stage.is_none() { spare_room(ui.ctx().viewport_rect(), col, m, square_cover) } else { 0.0 };
        let lift = spread_rows(spare, thin);
        let transport = Rect::from_center_size(pos2(col.center().x, foot.top() - 40.0 - lift.transport), vec2(col.width() - 2.0 * m, 64.0));
        let bar = Rect::from_center_size(pos2(col.center().x, foot.top() - 92.0 - lift.bar), vec2(col.width() - 2.0 * m - 84.0, 4.0));
        let wave_row = Rect::from_center_size(pos2(col.center().x, foot.top() - 56.0 - lift.wave), vec2(col.width() - 2.0 * (m - 6.0), 72.0));
        let row = Rect::from_min_max(pos2(col.left() + m - 8.0, foot.top() - 156.0 - lift.row), pos2(col.right() - m + 8.0, foot.top() - 112.0 - lift.row));
        let song_top = row.top() - 72.0 - (lift.song - lift.row);
        // the user's ask of 2026-12-14 ("I want the jacket to be seamless ... not a square
        // image"): the player takes the cover's colour, and held upright the cover fills the top
        // of the screen from edge to edge, under the status bar, fading into that colour above
        // the song (`phoneplayer::backdrop()`); the square in the middle still takes the taps,
        // the holds and the swipes, and shows the album's songs when the jacket is turned over
        let album_now = now.as_ref().and_then(|(p, _)| self.lib.album_of(p).cloned());
        let cover_key = track.as_ref().map(|t| t.song().album_key());
        let cover_tex = match (&now, &cover_key) {
            (Some((path, _)), Some(key)) => {
                let paths: Vec<String> = album_now.as_ref().map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.clone()]);
                self.covers.get_large(key, &paths)
            }
            _ => None,
        };
        let rgb = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
        let (mut tint_top, mut tint_bottom) = match cover_key.as_deref().and_then(|k| self.covers.colour(k)) {
            Some(c) => {
                let (t, b) = realhires::jacketcolour::backdrop(c, pal.dark);
                (rgb(t), rgb(b))
            }
            None => (pal.bg, pal.bg),
        };
        // ("Have whatever you have right now as a option": Settings → Appearance → Layout → Full-screen
        // cover on a phone → Square keeps the square jacket on the theme's background)
        let across = !self.state.layout.square_cover();
        // (APK 1.2: held upright, Up Next is a page over the player, `phonequeue.rs`; held
        // sideways it takes the cover's square)
        let stage_queue = up_next_on && side_stage.is_some();
        let seamless = across && side_stage.is_none() && !lyrics_shown && !stage_queue && cover_tex.is_some();
        // the user's report on 1.0 of 2026-12-14 ("when you flip it the back shrinks and the
        // original image (front) is still displayed"): turned over, the back's picture fills the
        // cover's place instead of the front, and while it turns the jacket paints the turn there
        // (Android 1.3.0, the user's report of 2026-12-15, "Weird artifact during rotation of
        // jacket": the back's picture stays while its songs fade in after the turn; it was left
        // out then, so the screen showed only the colour for a moment)
        let turned = seamless && album_now.is_some() && (self.np_songs || self.jacket.turning());
        let back_tex = album_now.as_ref().and_then(|a| self.jacket.back_texture(&a.key));
        let face = match (seamless, turned) {
            (true, false) => cover_tex.clone(),
            (true, true) if self.np_songs && !self.jacket.in_turn() => back_tex,
            _ => None,
        };
        // ---- APK 1.2 (the user's ask of 2026-12-14, "Are you going to add swiping song
        // animation?"): the picture follows a finger sideways, the next song's picture coming
        // in after it from the right (the previous one's from the left), and the player's colour
        // turning into that song's on the way (`phoneanim::cover_slide()`); the back of the
        // jacket changes the song without moving
        let stage_at = side_stage.unwrap_or_else(|| Rect::from_min_max(pos2(area.left() + m, area.top() + 64.0), pos2(area.right() - m, song_top - 16.0)));
        let square_side = stage_at.width().min(stage_at.height()).max(80.0);
        let square = Rect::from_center_size(stage_at.center(), vec2(square_side, square_side));
        let slide_w = if seamless {
            crate::phoneplayer::seamless_rect(ui.ctx().viewport_rect(), song_top - 8.0).width()
        } else {
            square.width() + crate::jacket::SLIDE_GAP
        };
        let can_slide = now.is_some() && !lyrics_shown && !stage_queue && !(up_next_on && side_stage.is_none()) && !self.jacket.turning();
        let next_path = self.queue.as_ref().and_then(|q| q.up_next(1).into_iter().next());
        let prev_path = self.queue.as_ref().and_then(|q| q.previous_song().map(String::from));
        let (slide_dx, slide_to) = self.cover_slide(ui.ctx(), square, slide_w, can_slide, prev_path.is_some());
        let shown_dx = if self.np_songs { 0.0 } else { slide_dx };
        // (both neighbours' pictures are asked for while the player shows, so they are there
        // when a finger comes)
        let next_cover = match &next_path {
            Some(p) if now.is_some() => self.cover_and_tint(p, pal),
            _ => (None, None),
        };
        let prev_cover = match &prev_path {
            Some(p) if now.is_some() => self.cover_and_tint(p, pal),
            _ => (None, None),
        };
        let (beside, beside_tint) = match shown_dx {
            d if d < 0.0 => next_cover,
            d if d > 0.0 => prev_cover,
            _ => (None, None),
        };
        if let Some((t, b)) = beside_tint {
            let f = (shown_dx.abs() / slide_w.max(1.0)).clamp(0.0, 1.0);
            tint_top = tint_top.lerp_to_gamma(t, f);
            tint_bottom = tint_bottom.lerp_to_gamma(b, f);
        }
        // (the song changes once the picture coming in is in place; this frame still shows it
        // there, the next one the new song)
        match slide_to {
            Some(1) => self.next(),
            Some(-1) => self.previous_song_now(),
            _ => {}
        }
        // Android 1.3.0 (the user's ask of 2026-12-15, "where I tilt my phone, the jacket also
        // looks like moving"): the cover's front follows the phone's tilt (`phonetilt.rs`; the
        // sensor listens only while the player shows with the setting on)
        let strength = crate::phonetilt::strength(&self.scanner.cfg);
        let tilt = if crate::phonetilt::on(self) {
            self.phone.tilt.want();
            let s = self.phone.tilt.shift(ui.ctx(), strength);
            (!self.np_songs && !self.jacket.turning()).then_some(s)
        } else {
            None
        };
        if across {
            let dx = if face.is_some() && !self.np_songs { shown_dx } else { 0.0 };
            // (while the jacket turns, it paints the turn across the cover's place)
            let picture = face.is_some() || (turned && self.jacket.in_turn());
            hits.seamless = crate::phoneplayer::backdrop_sliding(ui, tint_top, tint_bottom, face.as_ref(), song_top - 8.0, dx, beside.as_ref(), picture, tilt.filter(|_| face.is_some()).map(|t| (t, strength.max)));
        }
        self.phone.tilt.shown = tilt.unwrap_or_default();
        self.jacket.slide = (!seamless && shown_dx != 0.0).then(|| (shown_dx, beside.clone(), side_stage.unwrap_or(ui.ctx().viewport_rect())));
        // (its colour and cover, for its slide down when it is left: `phoneanim.rs`)
        self.phone.anim.ghost = Some(match across {
            true => crate::phoneanim::Ghost { top: tint_top, bottom: tint_bottom, cover: face.as_ref().map(|t| t.id()), fade_end: song_top - 8.0 },
            false => crate::phoneanim::Ghost { top: pal.bg, bottom: pal.bg, cover: None, fade_end: song_top - 8.0 },
        });
        self.jacket.seamless_at = seamless.then(|| {
            let screen = ui.ctx().viewport_rect();
            let place = crate::phoneplayer::seamless_rect(screen, song_top - 8.0);
            // the back's texts: below the header, inside the screen, down to the song's title
            // (APK 1.2, the user's report of 2026-12-14 "So much free space for album content,
            // use free space": the songs went no lower than the picture, half the screen)
            let texts = Rect::from_min_max(pos2(col.left() + 4.0, col.top() + 62.0), pos2(col.right() - 4.0, song_top - 8.0));
            (place, texts, tint_top, tint_bottom)
        });
        // ---- the top: back to the page, where it plays from
        let exit = Rect::from_min_size(pos2(col.left() + m - 6.0, col.top() + 10.0), vec2(40.0, 40.0));
        let resp = icon_at(ui, exit, Icon::ChevronDown, false, true, tr!("Leave full screen (Esc)"), "fs-exit");
        hits.buttons.push(("exit", exit));
        if resp.clicked() {
            self.leave_full_screen();
            return;
        }
        // ---- the foot (drawn first, below): Play On, where the songs play from, Up Next
        if self.phone_fs_foot(ui, pal, foot, up_next_on && !lyrics_shown, &mut hits.buttons) {
            up_next_on = !(up_next_on && !lyrics_shown);
            lyrics_on = false;
        }
        // Android 1.3.0 (the user's ask of 2026-12-15, "move playing from to the bottom dead space
        // and then make the letters move like name of artist track name"): "Playing from" and its
        // name between Play On and Up Next, the name moving when too long; a tap opens its page
        if now.is_some() && !self.queue_name.is_empty() && !self.playing_from_album() {
            if let Some(page) = self.phone_playing_from(ui, pal, foot, &mut hits) {
                self.full_screen_go(page);
                return;
            }
        }
        let title = track.as_ref().map(|t| t.display_title()).unwrap_or_default();
        let song = now.as_ref().map(|(p, _)| (p.as_str(), title.as_str()));
        self.phone_fs_row(ui, pal, row, song, track.as_ref(), &mut hits.buttons);
        if !thin {
            let playing = now.as_ref().zip(track.as_ref()).map(|((p, active), t)| (p.as_str(), t.duration, *active));
            self.phone_wave_row(ui, pal, wave_row, playing, &mut hits);
        } else {
        hits.transport = Some(transport);
        // Play / Pause in the middle of the screen, Previous to its left and Next to its right
        // (the user's report of 2026-12-11: the row sat left of the middle; Shuffle and Repeat
        // are in the row above since 2026-12-14)
        let scale = 1.25;
        let gap = 28.0;
        let play = Rect::from_center_size(transport.center(), egui::Vec2::splat(42.0 * scale));
        let side = |from: f32, to: f32| Rect::from_min_max(pos2(from, transport.top()), pos2(to, transport.bottom()));
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(side(transport.left(), play.left() - gap)).layout(egui::Layout::right_to_left(Align::Center)).id_salt("fs-transport-left"),
            |ui| self.previous_button(ui, scale),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(play).layout(egui::Layout::left_to_right(Align::Center)).id_salt("fs-transport"), |ui| {
            self.play_button(ui, scale);
        });
        hits.buttons.push(("play", play));
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(side(play.right() + gap, transport.right())).layout(egui::Layout::left_to_right(Align::Center)).id_salt("fs-transport-right"),
            |ui| self.next_button(ui, scale),
        );
        if let (Some((_, active)), Some(t)) = (&now, &track) {
            let p = ui.painter().clone();
            self.position_bar(ui, &p, pal, bar, ui.scope_id().with("fs-seek"), t.duration, *active, 12.0);
            hits.seek = Some(bar);
        }
        }
        if let (Some((path, _)), Some(t)) = (&now, &track) {
            // the song (its album), its artists (each their page), Dislike, Like and ⋯
            let buttons_w = 132.0;
            let room = col.width() - 2.0 * m - buttons_w;
            let pos = pos2(col.left() + m, song_top);
            // the title, and "artist - album" under it, each moving when too long (APK 1.2)
            let (r, rects, tapped) = self.phone_song_lines(ui, pal, path, t, pos, song_top + 40.0, room, (look::title(21.0), look::text(15.0)));
            hits.title = Some(r);
            hits.artists = rects;
            match tapped {
                Some(crate::pages::Link::Album) => {
                    if let Some(key) = self.lib.album_of(path).map(|a| a.key.clone()) {
                        self.full_screen_go(Page::Album(key));
                        return;
                    }
                }
                Some(crate::pages::Link::Artist(name)) => {
                    self.leave_full_screen();
                    self.open_artist(&name);
                    return;
                }
                None => {}
            }
            let more = Rect::from_min_size(pos2(col.right() - m - 40.0, song_top + 6.0), vec2(40.0, 40.0));
            let r = icon_at(ui, more, Icon::More, false, true, tr!("More"), "fs-more");
            hits.buttons.push(("more", more));
            // only what has no control of its own on the phone's player (the user's ask of
            // 2026-12-14: Lyrics = swipe up, Playback info = hold the quality pill, Up Next = its
            // button, the album = tap the cover): the volume, the Equalizer when it is not one
            // of the tabs, then the song's own menu, popping out of ⋯ as the EQ tab's ⋮ does
            let p2 = path.clone();
            let before = self.page.clone();
            self.phone_song_popup(&r, pal, &p2, &[], true);
            if self.page != before || self.full_screen.is_none() {
                return;
            }
            // Like and Dislike side by side, left of ⋯ (the user's ask of 2026-12-14)
            let liked = self.state.is_liked(path);
            let like = more.translate(vec2(-44.0, 0.0));
            let r = icon_at(ui, like, if liked { Icon::HeartFilled } else { Icon::Heart }, liked, true, if liked { tr!("Unlike") } else { tr!("Like") }, "fs-like");
            hits.buttons.push(("like", like));
            if r.clicked() {
                self.toggle_like(path);
            }
            let disliked = self.state.is_disliked(path);
            let dislike = like.translate(vec2(-44.0, 0.0));
            let r = icon_at(ui, dislike, Icon::ThumbDown, disliked, true, if disliked { tr!("Remove dislike") } else { tr!("Dislike") }, "fs-dislike");
            hits.buttons.push(("dislike", dislike));
            if r.clicked() {
                self.toggle_dislike(path);
            }
        }
        // ---- the middle: the cover, the lyrics or Up Next
        let stage = side_stage.unwrap_or_else(|| Rect::from_min_max(pos2(area.left() + m, area.top() + 64.0), pos2(area.right() - m, song_top - 16.0)));
        match (&now, &track) {
            (Some((path, _)), Some(_)) if lyrics_shown => {
                hits.lyrics = Some(stage);
                let path = path.clone();
                ui.scope_builder(egui::UiBuilder::new().max_rect(stage).id_salt("fs-lyrics"), |ui| {
                    self.np_lyrics(ui, pal, &path, lyrics.clone(), false, true);
                });
                // (APK 1.2: the ✕ over the lyrics goes back to the cover)
                if crate::pages::phone_lyrics_closed(ui.ctx()) {
                    lyrics_on = false;
                }
            }
            _ if stage_queue => {
                ui.painter().rect_filled(stage, CornerRadius::same(12), pal.sidebar);
                hits.up_next_panel = Some(stage);
                ui.scope_builder(egui::UiBuilder::new().max_rect(stage.shrink(12.0)).id_salt("fs-up-next"), |ui| {
                    self.up_next(ui, pal);
                });
            }
            (Some((path, _)), Some(t)) => {
                let side = stage.width().min(stage.height()).max(80.0);
                let r = Rect::from_center_size(stage.center(), vec2(side, side));
                let album = album_now.clone();
                let tex = cover_tex.clone();
                hits.cover = Some(r);
                // the user's asks of 2026-12-13: the cover is Now Playing's jacket (`jacket.rs`);
                // a tap opens the album, holding it turns it over to the album's songs (and back),
                // a swipe left or right plays the next or the previous song (APK 1.2: the picture
                // follows the finger, `phoneanim::cover_slide()`), a swipe up shows the
                // lyrics and a swipe down leaves the full-screen player, which follows the finger
                // down (APK 1.2, `phoneanim::player_pull()`); on the back, up and down scroll its
                // songs instead
                let back = self.np_songs && album.is_some();
                // (Android 1.4.0: anywhere on the picture, which reaches the screen's sides, while
                // the finger is still down)
                let lift = crate::phone::is_phone(ui.ctx()) && self.lyrics_swipe(ui.ctx(), stage.expand2(vec2(m, 0.0)), !back && has_lyrics);
                // (the cover itself is painted across the screen above when `seamless`)
                self.jacket.seamless = seamless;
                // (the square jacket leans with the phone's tilt a little, Android 1.3.0)
                let lean = if seamless { egui::Vec2::ZERO } else { tilt.unwrap_or_default() * 0.6 };
                let action = self.np_jacket(ui, pal, r.translate(lean), stage, tex.as_ref(), path, album.as_ref(), &t.display_album());
                self.jacket.seamless = false;
                match action {
                    crate::jacket::Action::OpenAlbum => {
                        if let Some(a) = album {
                            self.full_screen_go(Page::Album(a.key));
                            return;
                        }
                    }
                    crate::jacket::Action::OpenArtist(name) => {
                        self.leave_full_screen();
                        self.open_artist(&name);
                        return;
                    }
                    crate::jacket::Action::Nothing => {}
                }
                // (a swipe sideways is the picture's own slide, above)
                if lift {
                    lyrics_on = true;
                    up_next_on = false;
                }
            }
            _ => {
                ui.painter().text(stage.center(), Align2::CENTER_CENTER, tr!("Nothing is playing"), look::title(20.0), pal.secondary);
            }
        }
        // APK 1.2 (the user's ask of 2026-12-14, "Queue button should redirect to downwards and
        // show queue list"): held upright, Up Next is a page of its own over the player
        if side_stage.is_none() {
            if self.phone_queue(ui.ctx(), pal, up_next_on && !lyrics_shown) {
                up_next_on = false;
            }
            if up_next_on {
                hits.up_next_panel = self.phone.queue.hit("page");
            }
        }
        if let Some(fs) = self.full_screen.as_mut() {
            fs.lyrics = lyrics_on;
            fs.up_next = up_next_on;
            fs.hits = hits;
        }
    }
}

/// Android 1.3.1: how far the rows of the phone's full-screen player, held upright, may move up
/// (points): the room between where the song started before (58 + 228 points above the
/// column's foot) and the end of the picture above it, the seamless picture's most
/// (`phoneplayer::SEAMLESS_MAX` times the screen's width, and the 8 points of its fade) or the
/// square jacket's place (64 points from the column's top, its width less the margins, and 16
/// points under it); nothing on a screen with no such room, at most `SPREAD_MOST`.
pub(crate) fn spare_room(screen: Rect, col: Rect, margin: f32, square: bool) -> f32 {
    let song_top = col.bottom() - 58.0 - 228.0;
    let picture_end = if square {
        col.top() + 64.0 + (col.width() - 2.0 * margin) + 16.0
    } else {
        screen.top() + screen.width() * crate::phoneplayer::SEAMLESS_MAX + 8.0
    };
    (song_top - picture_end).clamp(0.0, SPREAD_MOST)
}

/// The most the rows move up (a tablet held upright keeps them where they were).
const SPREAD_MOST: f32 = 140.0;

/// How far each row moves up for `spare` points of room: shared out evenly between the gaps
/// above the foot (Play On and Up Next), so with the waveform (three gaps: the foot and the
/// waveform, the waveform and the row of +, the row of + and the song) each gap grows by a
/// third, and with the thin bar (four: the foot and Previous, Play and Next, the bar, the row of
/// +, the song) by a quarter.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Lift {
    pub transport: f32,
    pub bar: f32,
    pub wave: f32,
    pub row: f32,
    pub song: f32,
}

pub(crate) fn spread_rows(spare: f32, thin: bool) -> Lift {
    if thin {
        let g = spare / 4.0;
        Lift { transport: g, bar: 2.0 * g, wave: 0.0, row: 3.0 * g, song: spare }
    } else {
        let g = spare / 3.0;
        Lift { transport: 0.0, bar: 0.0, wave: g, row: 2.0 * g, song: spare }
    }
}

#[cfg(test)]
mod spread_tests {
    use super::*;

    /// Android 1.3.1: the room under the picture of a tall phone goes to the rows, none on a
    /// short screen or a tablet held upright, and every gap grows alike.
    #[test]
    fn the_rows_share_the_room_under_the_picture_131() {
        let screen = |w: f32, h: f32| Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
        let tall = screen(412.0, 915.0);
        let room = spare_room(tall, tall, 20.0, false);
        assert!((room - (915.0 - 286.0 - (412.0 * crate::phoneplayer::SEAMLESS_MAX + 8.0))).abs() < 0.01, "{room}");
        assert_eq!(spare_room(screen(412.0, 700.0), screen(412.0, 700.0), 20.0, false), 0.0, "a short screen");
        assert_eq!(spare_room(screen(800.0, 1280.0), screen(800.0, 1280.0), 20.0, false), 0.0, "a tablet");
        assert_eq!(spare_room(screen(412.0, 2400.0), screen(412.0, 2400.0), 20.0, false), SPREAD_MOST);
        let square = spare_room(tall, tall, 20.0, true);
        assert_eq!(square, (629.0f32 - (64.0 + 372.0 + 16.0)).min(SPREAD_MOST), "the square jacket's place");
        let w = spread_rows(90.0, false);
        assert_eq!((w.wave, w.row, w.song), (30.0, 60.0, 90.0));
        let t = spread_rows(80.0, true);
        assert_eq!((t.transport, t.bar, t.row, t.song), (20.0, 40.0, 60.0, 80.0));
        assert_eq!(spread_rows(0.0, false), Lift::default());
    }
}
