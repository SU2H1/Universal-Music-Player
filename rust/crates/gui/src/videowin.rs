//! A song's music video inside the player (issue #13 item 31, the user's choice of 2026-12-13: on
//! Windows and macOS; Linux opens the browser), in one of two places (`Where`):
//!
//! - in place of its cover, on Now Playing and in the full-screen player (2.52, the user's ask of
//!   2026-12-25: "allow user to watch music video within the player, it should replace jacket"),
//!   for a song with an address of its own (`musicvideo.rs`): `watch_in_cover()`, drawn by
//!   `video_in_place()`;
//! - in the Music Video window, for the YouTube search of a song without one: `open_video()`,
//!   `video_window()`.  Show in Place of the Cover keeps the video chosen there as the song's own.
//!
//! In place of the cover a YouTube video is shown in YouTube's player for other sites (a page of
//! the player's own, `videopage.html`); when its owner lets it play on YouTube only, that player
//! says so and YouTube's own page of the video takes its place (`refused`).
//!
//! The song playing pauses and leaves the sound device to the video (`Engine::lend_device()`:
//! bit-perfect playback has the device for itself, so a video had no sound), and a song that plays
//! closes the video.
//!
//! The page itself is a view of the system (`webview.rs`) that lies over everything the player
//! draws, so `place_video()`, which runs after each frame, puts it exactly over its place and
//! hides it while anything of the player lies in front (`covered()`: a menu, a tooltip, another
//! window) or the place was not drawn (another page, Who's Listening?; the video pauses then).
//! When the view cannot be made, the page opens in the browser and the log says why.

use std::sync::mpsc::{channel, Receiver, Sender};

use egui::{pos2, vec2, Align2, Color32, LayerId, Order, Rect, RichText, Ui};
use realhires::i18n::tr_name;
use realhires::tr;
use realhires::videolink::{self, Video};

use crate::look::{self, Palette};
use crate::player::{NowPlaying, Page, Player};
use crate::webview::{Said, Show};

/// Where the video is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Where {
    /// the Music Video window
    Window,
    /// in place of the song's cover
    Cover,
}

/// The music video while it is shown.
pub struct VideoWindow {
    /// the song's file, and its title and artist
    pub path: String,
    pub song: String,
    pub url: String,
    pub place: Where,
    /// where the page goes and the layer it was drawn on, when its place was drawn this frame
    pub page: Option<Rect>,
    layer: LayerId,
    /// whether something of the player lies over the page
    pub covered: bool,
    /// YouTube's player will not play the video here: YouTube's own page is shown
    pub refused: bool,
    /// the page is in full screen (Windows)
    pub full: bool,
    /// Lyrics only was on when the video took the cover's place, and comes back with the cover
    lyrics_only: bool,
    /// the frames in a row that did not draw its place
    away: u8,
    /// what the page says, and the computer's default output, when the songs go to another one
    pub tell: Sender<Heard>,
    heard: Receiver<Heard>,
    output: Option<String>,
    #[cfg(any(windows, target_os = "macos"))]
    view: Option<crate::webview::View>,
}

/// What comes back from the page and from the thread that asks for the default output.
#[derive(Debug)]
pub enum Heard {
    Said(Said),
    Output(String),
}

fn window_id() -> egui::Id {
    egui::Id::unique("player-video-window")
}

/// The smallest height of a video: YouTube asks for 200 px or more.
const LEAST: f32 = 200.0;

/// A page made for a whole browser window is drawn as if its place were about this wide.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
const PAGE_WIDTH: f32 = 1000.0;

/// Whether anything drawn in front of `layer` touches `page`.
pub fn covered(ctx: &egui::Context, layer: LayerId, page: Rect) -> bool {
    ctx.memory(|m| {
        // (the pages' own layer, behind every other, is not one of these)
        let behind = m.layer_ids().position(|l| l == layer).map_or(0, |i| i + 1);
        m.layer_ids()
            .skip(behind)
            .filter(|l| l.order != Order::Debug && m.areas().is_visible(l))
            .filter_map(|l| m.area_rect(l.id))
            .any(|r| r.is_positive() && r.intersects(page))
    })
}

/// The page around YouTube's player for the video `id`.
fn own_page(id: &str, start: u32) -> String {
    let page = include_str!("videopage.html");
    page.replace("{lang}", realhires::i18n::language()).replace("{id}", id).replace("{start}", &start.to_string())
}

/// The page's place: black until the view lies over it, and why it does not.
fn paint_place(ui: &Ui, rect: Rect, covered: bool) {
    ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
    if covered {
        // (seen only beside what covers it)
        let font = egui::TextStyle::Body.resolve(ui.style());
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, tr!("The video is shown again once nothing lies over it."), font, Color32::from_gray(160));
    }
}

impl Player {
    /// Show `url` for the song at `path` in the Music Video window.
    pub fn open_video(&mut self, path: &str, url: &str) {
        self.show_video(path, url, Where::Window);
    }

    /// 2.52: show `url`, the video of the song at `path`, in place of its cover: Now Playing (or
    /// the full-screen player, when it is open) shows that song, paused.
    pub fn watch_in_cover(&mut self, path: &str, url: &str) {
        self.show_video(path, url, Where::Cover);
        if self.now.as_ref().is_none_or(|n| n.path != path) {
            self.make_ready(path);
        }
        if self.full_screen.is_none() {
            self.go(Page::NowPlaying);
        }
    }

    /// Whether the video of the song at `path` is shown in place of its cover.
    pub fn video_in_cover(&self, path: &str) -> bool {
        self.video_win.as_ref().is_some_and(|w| w.place == Where::Cover && w.path == path)
    }

    fn show_video(&mut self, path: &str, url: &str, place: Where) {
        let song = self.lib.track(path).map(|t| tr!("{title} — {artist}", title = t.display_title(), artist = tr_name(&t.display_artist()))).unwrap_or_default();
        self.engine.lend_device();
        self.remember_position();
        let mut w = self.video_win.take().unwrap_or_else(|| {
            let (tell, heard) = channel();
            VideoWindow {
                path: String::new(),
                song: String::new(),
                url: String::new(),
                place,
                page: None,
                layer: LayerId::background(),
                covered: false,
                refused: false,
                full: false,
                lyrics_only: false,
                away: 0,
                tell,
                heard,
                output: None,
                #[cfg(any(windows, target_os = "macos"))]
                view: None,
            }
        });
        (w.path, w.song, w.url, w.place, w.refused) = (path.to_string(), song, url.to_string(), place, false);
        if place == Where::Cover {
            // the lyrics make room for the video
            w.lyrics_only |= std::mem::take(&mut self.lyrics_wide);
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(v) = &w.view {
            v.show(&w.shown());
        }
        self.ask_default_output(&w);
        self.video_win = Some(w);
    }

    /// A song waits at its start, paused, as the one playing: it comes into the queue after the
    /// current one (or begins one), and the songs after that follow it.
    fn make_ready(&mut self, path: &str) {
        self.flush_listening();
        match self.queue.as_mut().filter(|q| q.current().is_some()) {
            Some(q) => q.cross_to(path),
            None => self.start_queue(path),
        }
        self.engine.tell_track(self.lib.track(path).cloned());
        let token = self.engine.cue(path, 0.0, crate::player::song_of(self.lib.track(path)));
        self.now = Some(NowPlaying { token, path: path.to_string(), active: true });
        self.message = None;
        self.remember_position();
        self.update_next();
    }

    /// The songs go to an output chosen in Settings, but the page's sound to the computer's
    /// default one, which is asked for on a thread of its own (a driver may take its time).
    fn ask_default_output(&self, w: &VideoWindow) {
        if self.scanner.cfg.output_device.trim().is_empty() {
            return;
        }
        let (tell, ctx) = (w.tell.clone(), self.ctx.clone());
        let _ = std::thread::Builder::new().name("default-output".into()).spawn(move || {
            if let Some(name) = crate::audio::default_device_name() {
                let _ = tell.send(Heard::Output(name));
                ctx.request_repaint();
            }
        });
    }

    /// The window: the song, Show in Place of the Cover, Open in Browser, and the page's place
    /// under them.
    pub fn video_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(w) = self.video_win.as_mut().filter(|w| w.place == Where::Window) else { return };
        let screen = ctx.content_rect();
        let mut open = true;
        let (mut browser, mut cover) = (false, false);
        // the video chosen on the page (a search, at first)
        let address = w.address();
        let chosen = videolink::video(&address) != Video::Page;
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        egui::Window::new(tr!("Music Video"))
            .id(window_id())
            .collapsible(false)
            .resizable(true)
            .default_size([(screen.width() - 80.0).clamp(320.0, 960.0), (screen.height() - 160.0).clamp(240.0, 620.0)])
            .min_size([320.0, 240.0])
            .max_width(screen.width() - 20.0)
            .max_height(screen.height() - 60.0)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        browser = crate::style::flat_button(ui, tr!("Open in Browser"), true).clicked();
                        cover = crate::style::flat_button(ui, tr!("Show in Place of the Cover"), chosen)
                            .on_disabled_hover_text(tr!("Choose a video on the page first."))
                            .clicked();
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(&w.song).color(pal.secondary)).truncate());
                        });
                    });
                });
                if let Some(note) = w.output_note(&self.scanner.cfg.output_device) {
                    ui.add(egui::Label::new(RichText::new(note).font(look::text(12.0)).color(pal.secondary)).truncate());
                }
                ui.add_space(4.0);
                let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
                paint_place(ui, rect, w.covered);
                w.page = Some(rect);
                w.layer = ui.layer_id();
            });
        if browser {
            self.close_video();
            self.open_in_browser(&address);
        } else if cover {
            // the song's own video from now on
            let path = w.path.clone();
            let url = match videolink::video(&address) {
                Video::YouTube { id, start } => videolink::youtube_page(&id, start),
                _ => address,
            };
            if self.set_video_url(&path, &url).is_ok() {
                self.watch_in_cover(&path, &url);
            }
        } else if !open {
            self.close_video();
        }
    }

    /// 2.52: the video in place of its song's cover, as large as `room` allows, with Open in
    /// Browser and Back to the Cover above it; returns the video's place.
    pub(crate) fn video_in_place(&mut self, ui: &mut Ui, pal: &Palette, room: Rect) -> Rect {
        let Some(w) = self.video_win.as_mut() else { return room };
        let mut notes: Vec<String> = vec![];
        if w.refused {
            notes.push(tr!("This video plays only on YouTube's own page.").to_string());
        }
        notes.extend(w.output_note(&self.scanner.cfg.output_device));
        let head = 32.0 + 18.0 * notes.len() as f32;
        // a video is 16:9; a page has something above and below it too
        let shape = if w.is_page() { 0.72 } else { 9.0 / 16.0 };
        let tall = (room.height() - head).max(LEAST);
        let width = room.width().min(tall / shape);
        let height = (width * shape).max(LEAST).min(tall);
        let top = room.center().y - (head + height) / 2.0;
        let rect = Rect::from_min_size(pos2(room.center().x - width / 2.0, top + head), vec2(width, height));
        for (i, note) in notes.iter().enumerate() {
            let text = crate::pages::elided(ui, note, look::text(12.0), pal.secondary, room.width());
            let at = pos2(room.center().x - text.size().x / 2.0, top + 18.0 * i as f32);
            ui.painter().galley(at, text, pal.secondary);
        }
        let row = Rect::from_min_max(pos2(room.left(), rect.top() - 32.0), pos2(room.right(), rect.top() - 4.0));
        let (mut browser, mut back) = (false, false);
        ui.scope_builder(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("video-in-place"), |ui| {
            ui.add_space(room.right() - rect.right());
            back = crate::style::flat_button(ui, tr!("Back to the Cover"), true).clicked();
            browser = crate::style::flat_button(ui, tr!("Open in Browser"), true).clicked();
        });
        paint_place(ui, rect, w.covered);
        w.page = Some(rect);
        w.layer = ui.layer_id();
        if browser {
            let url = w.address();
            self.close_video();
            self.open_in_browser(&url);
        } else if back {
            self.close_video();
        }
        rect
    }

    pub fn close_video(&mut self) {
        let Some(w) = self.video_win.take() else { return };
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(v) = &w.view {
            v.give_back_keyboard();
        }
        self.lyrics_wide |= w.lyrics_only;
        if w.full && self.full_screen.is_none() {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        self.ctx.request_repaint();
    }

    /// What the page and the thread said since the last frame.
    fn video_heard(&mut self, ctx: &egui::Context) {
        let Some(w) = self.video_win.as_mut() else { return };
        while let Ok(heard) = w.heard.try_recv() {
            match heard {
                Heard::Said(Said::Refused(why)) if w.place == Where::Cover && !w.refused => {
                    realhires::applog::info("browser", &format!("YouTube's player does not play {} here (its error {why}), so YouTube's own page is shown.", w.url));
                    w.refused = true;
                    #[cfg(any(windows, target_os = "macos"))]
                    if let Some(v) = &w.view {
                        v.show(&w.shown());
                    }
                }
                Heard::Said(Said::Refused(_)) => {}
                Heard::Said(Said::Full(full)) => {
                    if w.full != full {
                        w.full = full;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(full || self.full_screen.is_some()));
                    }
                }
                Heard::Output(name) => w.output = Some(name),
            }
            ctx.request_repaint();
        }
    }

    /// After each frame: whether the page can be seen, and (with the window of the system) the
    /// view made, put in its place or hidden.
    pub fn place_video(&mut self, ctx: &egui::Context, _window: Option<&eframe::Frame>) {
        self.video_heard(ctx);
        let now = self.now.as_ref().map(|n| n.path.as_str());
        if self.video_win.as_ref().is_some_and(|w| w.place == Where::Cover && now != Some(w.path.as_str())) {
            self.close_video(); // (another song has the cover's place now)
        }
        let Some(w) = self.video_win.as_mut() else { return };
        let page = w.page.take();
        let covers = page.is_some_and(|r| covered(ctx, w.layer, r));
        if covers != w.covered {
            w.covered = covers;
            ctx.request_repaint();
        }
        if covers {
            // (a menu that closes is still counted for one frame)
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // out of sight for more than a frame, the video pauses (YouTube does not allow it to play
        // on unseen)
        let left = page.is_none() && !w.full;
        w.away = if left { w.away.saturating_add(1) } else { 0 };
        if left && w.away < 3 {
            ctx.request_repaint();
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(window) = _window {
            let k = ctx.pixels_per_point();
            let page = if w.full { Some(ctx.viewport_rect()) } else { page.filter(|_| !covers) };
            let zoom = match page {
                Some(r) if w.place == Where::Cover && w.is_page() && !w.full => (r.width() / PAGE_WIDTH).clamp(0.5, 1.0) as f64,
                _ => 1.0,
            };
            let place = page.map(|r| {
                let (a, b) = ((r.min.to_vec2() * k).round(), (r.max.to_vec2() * k).round());
                [a.x as i32, a.y as i32, (b.x - a.x) as i32, (b.y - a.y) as i32]
            });
            match (&mut w.view, place) {
                (Some(v), place) => {
                    v.place(place);
                    if place.is_some() {
                        v.zoom(zoom);
                    }
                    if w.away == 2 {
                        v.pause();
                    }
                    if ctx.input(|i| i.pointer.any_pressed()) {
                        v.give_back_keyboard(); // (a click on the player, not on the page)
                    }
                }
                (None, Some(place)) => {
                    let data = realhires::store::data_dir().join("webview");
                    let open_link: fn(&str) = |url| {
                        let _ = crate::web::open_url(url);
                    };
                    let (tell, repaint) = (w.tell.clone(), ctx.clone());
                    let tell = Box::new(move |said| {
                        let _ = tell.send(Heard::Said(said));
                        repaint.request_repaint();
                    });
                    match crate::webview::View::open(window, &w.shown(), place, &data, open_link, tell) {
                        Ok(v) => w.view = Some(v),
                        Err(e) => {
                            realhires::applog::warning("browser", &format!("the video could not be shown in the player, so it opens in the browser: {e}"));
                            let url = w.url.clone();
                            self.close_video();
                            self.open_in_browser(&url);
                        }
                    }
                }
                (None, None) => {}
            }
        }
    }
}

impl VideoWindow {
    /// What the view shows: in place of the cover YouTube's player for other sites (unless it
    /// refused), else the page at the song's address.
    pub fn shown(&self) -> Show {
        match videolink::video(&self.url) {
            Video::YouTube { id, start } if self.place == Where::Cover => {
                if self.refused {
                    Show::Address(videolink::youtube_page(&id, start))
                } else {
                    Show::Page(own_page(&id, start))
                }
            }
            _ => Show::Address(self.url.clone()),
        }
    }

    /// Whether a whole page is shown, not only the video.
    fn is_page(&self) -> bool {
        self.refused || videolink::video(&self.url) == Video::Page
    }

    /// Where the video is heard, when that is not where the songs are (`chosen` in Settings).
    fn output_note(&self, chosen: &str) -> Option<String> {
        let name = self.output.as_ref().filter(|n| n.as_str() != chosen.trim())?;
        Some(tr!("The video is heard on {device}, this computer's default output.", device = name))
    }

    /// The page shown now (a video chosen from the search), for Open in Browser.
    fn address(&self) -> String {
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(a) = self.view.as_ref().and_then(|v| v.address()) {
            return a;
        }
        self.url.clone()
    }
}
