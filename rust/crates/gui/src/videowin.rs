//! A song's music video inside the player (issue #13 item 31, the user's choice of 2026-12-13: on
//! Windows and macOS; Linux opens the browser), in one of these places (`Where`):
//!
//! - in place of its cover, on Now Playing and in the full-screen player (2.54, the user's ask of
//!   2026-12-25: "allow user to watch music video within the player, it should replace jacket"),
//!   for a song with a video of its own (`musicvideo.rs`): `watch_in_cover()`, drawn by
//!   `video_in_place()`.  On every other page it goes on in a small window (2.57,
//!   `video_corner()`; the user's ask of 2026-12-26: "Music Video with or without audio should not
//!   pause when I'm accessing other tabs"): YouTube does not allow a video that nobody sees;
//! - in the Music Video window, for the YouTube search of a song without one: `open_video()`,
//!   `video_window()`.  Show in Place of the Cover keeps the video chosen there as the song's own.
//!
//! The song plays, and its video runs beside it without a sound, in step with it; Hear the Video
//! turns that around (2.57, `videosound.rs`).  A song that plays instead closes the video.
//!
//! In place of the cover a YouTube video is shown in YouTube's player for other sites (a page of
//! the player's own, `videopage.html`); when its owner lets it play on YouTube only, that player
//! says so and YouTube's own page of the video takes its place (`refused`).
//!
//! The page itself is a view of the system (`webview.rs`) that lies over everything the player
//! draws, so `place_video()`, which runs after each frame, puts it exactly over its place and
//! hides it while anything of the player lies in front (`covered()`: a menu, a tooltip, another
//! window) or the place was not drawn (Who's Listening?; the video pauses then).  When the view
//! cannot be made, the page opens in the browser and the log says why.
//!
//! An add-on's stage can show the song's video too (`stage_video()`, the shape `video`; the user's
//! ask of 2026-12-26 for Karaoke: "if you have a music video registered, the music video should be
//! playing/looping in the background"), always without its sound.
//!
//! 2.57 (the user's ask of 2026-12-26: "you can add your own video file"): a video file of this
//! computer is drawn by the player itself (`videofile.rs`), so it plays on Linux too, and
//! anything may lie over it.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, LayerId, Order, Rect, RichText, Ui};
use realhires::i18n::tr_name;
use realhires::tr;
use realhires::videolink::{self, Video};

use crate::look::{self, Palette};
use crate::player::{Page, Player};
use crate::videofile::VideoFile;
use crate::videosound::Voice;
use crate::webview::{Follow, Said, Show};

/// Where the video is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Where {
    /// the Music Video window
    Window,
    /// in place of the song's cover, and in a small window on the other pages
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
    /// 2.57: the pass that drew it in place of the cover last, and whether its small window is
    /// shown instead
    in_place: u64,
    pub corner: bool,
    /// 2.57: an add-on's stage opened it, and it goes with the stage; when the page's video runs
    /// (`Said::Shown`), or since when it was waited for
    pub staged: bool,
    pub(crate) runs: bool,
    waits: Instant,
    /// 2.57: a video file of this computer (`url` is its path), and its sound while it is heard
    pub file: Option<VideoFile>,
    pub(crate) voice: Option<Voice>,
    /// 2.57: the video is heard, and the song is not (`videosound.rs`)
    pub sound: bool,
    /// the song plays on another device, so it is paused while the video is heard, which plays
    /// (`going`) by itself
    pub(crate) apart: bool,
    pub(crate) going: bool,
    /// the song has ended while its video was heard: where, and the video goes on to its end
    pub(crate) over: Option<f64>,
    /// the page gets its sound only then
    pub(crate) hush: Option<Instant>,
    /// what the page was told last, and when
    pub told: Option<(Follow, Instant)>,
    /// the second of the song at which the page was opened
    from: u32,
    /// what the page says, and the computer's default output, when the songs go to another one
    pub tell: Sender<Heard>,
    pub(crate) heard: Receiver<Heard>,
    pub(crate) output: Option<String>,
    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) view: Option<crate::webview::View>,
    /// WebView2's own programs start, before `view` is opened
    #[cfg(windows)]
    pub(crate) start: Option<crate::webview::Start>,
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

/// A video on a stage that does not run after this long is given up.
const PATIENCE: Duration = Duration::from_secs(20);

/// The width of the video in the small window (at 16:9 it is that high).
const CORNER: f32 = 356.0;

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
fn paint_place(ui: &Ui, rect: Rect, w: &VideoWindow) {
    ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
    if w.starts() {
        egui::Spinner::new().color(Color32::from_gray(160)).paint_at(ui, Rect::from_center_size(rect.center(), egui::Vec2::splat(32.0)));
    } else if w.covered {
        // (seen only beside what covers it)
        let font = egui::TextStyle::Body.resolve(ui.style());
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, tr!("The video is shown again once nothing lies over it."), font, Color32::from_gray(160));
    }
}

impl Player {
    /// Show `url` for the song at `path`, which plays, in the Music Video window.
    pub fn open_video(&mut self, path: &str, url: &str) {
        self.play_for_video(path);
        self.show_video(path, url, None, Where::Window);
    }

    /// 2.54: show `url`, the video of the song at `path`, in place of its cover: Now Playing (or
    /// the full-screen player, when it is open) shows that song, which plays (2.57).
    pub fn watch_in_cover(&mut self, path: &str, url: &str) {
        self.play_for_video(path);
        self.show_video(path, url, None, Where::Cover);
        if self.full_screen.is_none() {
            self.go(Page::NowPlaying);
        }
    }

    /// 2.57: the same with a video file of this computer.
    pub fn watch_file(&mut self, path: &str, file: &str) {
        self.play_for_video(path);
        self.show_video(path, file, Some(VideoFile::open(&self.ctx, file)), Where::Cover);
        if self.full_screen.is_none() {
            self.go(Page::NowPlaying);
        }
    }

    /// Whether the video of the song at `path` is shown in place of its cover.
    pub fn video_in_cover(&self, path: &str) -> bool {
        self.video_win.as_ref().is_some_and(|w| w.place == Where::Cover && w.path == path)
    }

    pub(crate) fn show_video(&mut self, path: &str, url: &str, file: Option<VideoFile>, place: Where) {
        let song = self.lib.track(path).map(|t| tr!("{title} — {artist}", title = t.display_title(), artist = tr_name(&t.display_artist()))).unwrap_or_default();
        self.remember_position();
        if self.video_win.as_ref().is_some_and(|w| w.path != path) {
            self.give_song_its_sound();
        }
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
                in_place: 0,
                corner: false,
                staged: false,
                runs: false,
                waits: Instant::now(),
                file: None,
                voice: None,
                sound: false,
                apart: false,
                going: false,
                over: None,
                hush: None,
                told: None,
                from: 0,
                tell,
                heard,
                output: None,
                #[cfg(any(windows, target_os = "macos"))]
                view: None,
                #[cfg(windows)]
                start: None,
            }
        });
        (w.path, w.song, w.url, w.place, w.refused, w.staged) = (path.to_string(), song, url.to_string(), place, false, false);
        (w.file, w.voice) = (file, None);
        if place == Where::Cover {
            // the lyrics make room for the video
            w.lyrics_only |= std::mem::take(&mut self.lyrics_wide);
        }
        #[cfg(any(windows, target_os = "macos"))]
        if w.file.is_some() {
            w.view = None;
        }
        w.show_again(self.engine.position().unwrap_or(0.0));
        self.ask_default_output(&w);
        self.video_win = Some(w);
        self.ctx.request_repaint();
    }

    /// 2.57 (the user's ask of 2026-12-26: "the actual song file plays while the music video is
    /// muted as default"): the song whose video is asked for plays.  One that is not the song
    /// playing comes into the queue after it (or begins one), and the songs after that follow it.
    fn play_for_video(&mut self, path: &str) {
        match &self.now {
            Some(n) if n.path == path && n.active => {
                if !self.is_playing() {
                    self.toggle_play();
                }
                return;
            }
            Some(n) if n.path == path => {}
            _ => match self.queue.as_mut().filter(|q| q.current().is_some()) {
                Some(q) => q.cross_to(path),
                None => self.start_queue(path),
            },
        }
        self.play_path(path);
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

    /// The window: the song, Hear the Video (2.57), Show in Place of the Cover, Open in Browser, and
    /// the page's place under them; or the small window of a video whose cover is not shown.
    pub fn video_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        self.video_corner(ctx, pal);
        let Some(w) = self.video_win.as_mut().filter(|w| w.place == Where::Window) else { return };
        let screen = ctx.content_rect();
        let mut open = true;
        let (mut browser, mut cover, mut switch) = (false, false, false);
        // the video chosen on the page (a search, at first)
        let address = w.address();
        let chosen = videolink::video(&address) != Video::Page;
        ctx.request_repaint_after(Duration::from_millis(500));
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
                        switch = (chosen || w.sound) && crate::style::flat_button(ui, w.switch_text(), true).clicked();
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
                paint_place(ui, rect, w);
                w.page = Some(rect);
                w.layer = ui.layer_id();
            });
        if browser {
            self.video_to_browser(&address);
        } else if switch {
            self.switch_video_sound();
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

    /// The video leaves the player for the browser: the song pauses and leaves the sound device to
    /// it (2.54: bit-perfect playback has the device for itself, so a video had no sound).
    fn video_to_browser(&mut self, url: &str) {
        self.close_video();
        self.engine.lend_device();
        self.remember_position();
        self.open_in_browser(url);
    }

    /// 2.57: the video of a song whose cover is not on the page shown goes on in a small window,
    /// at first in the bottom right corner; closed, the cover is back.
    fn video_corner(&mut self, ctx: &egui::Context, pal: &Palette) {
        let stage = self.addons.stage.is_some();
        let pass = ctx.cumulative_pass_nr();
        let Some(w) = self.video_win.as_mut().filter(|w| w.place == Where::Cover && w.in_place != pass && !w.full && !stage) else { return };
        w.corner = true;
        let height = (CORNER * w.shape()).clamp(LEAST, 300.0);
        let (mut open, mut switch) = (true, false);
        egui::Window::new(tr!("Music Video"))
            .id(egui::Id::unique("player-video-corner"))
            .collapsible(false)
            .resizable(false)
            .pivot(Align2::RIGHT_BOTTOM)
            .default_pos(ctx.content_rect().right_bottom() - vec2(16.0, 100.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.allocate_ui_with_layout(vec2(CORNER, 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    switch = crate::style::flat_button(ui, w.switch_text(), true).clicked();
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&w.song).color(pal.secondary)).truncate());
                    });
                });
                let (rect, _) = ui.allocate_exact_size(vec2(CORNER, height), egui::Sense::hover());
                w.layer = ui.layer_id();
                w.paint(ui, rect);
                w.page = Some(rect);
            });
        if switch {
            self.switch_video_sound();
        } else if !open {
            self.close_video();
        }
    }

    /// 2.54: the video in place of its song's cover, as large as `room` allows, with Hear the Video
    /// (2.57), Open in Browser and Back to the Cover above it; returns the video's place.
    pub(crate) fn video_in_place(&mut self, ui: &mut Ui, pal: &Palette, room: Rect) -> Rect {
        let Some(w) = self.video_win.as_mut() else { return room };
        (w.in_place, w.corner) = (ui.ctx().cumulative_pass_nr(), false);
        let mut notes: Vec<String> = vec![];
        if w.refused {
            notes.push(tr!("This video plays only on YouTube's own page.").to_string());
        }
        notes.extend(w.output_note(&self.scanner.cfg.output_device));
        if w.hush.is_some() {
            notes.push(tr!("The video is heard in a few seconds.").to_string());
        }
        let head = 32.0 + 18.0 * notes.len() as f32;
        let shape = w.shape();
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
        let (mut browser, mut back, mut switch) = (false, false, false);
        ui.scope_builder(egui::UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("video-in-place"), |ui| {
            ui.add_space(room.right() - rect.right());
            back = crate::style::flat_button(ui, tr!("Back to the Cover"), true).clicked();
            browser = w.file.is_none() && crate::style::flat_button(ui, tr!("Open in Browser"), true).clicked();
            switch = crate::style::flat_button(ui, w.switch_text(), true).clicked();
        });
        w.layer = ui.layer_id();
        w.paint(ui, rect);
        w.page = Some(rect);
        if browser {
            let url = w.address();
            self.video_to_browser(&url);
        } else if switch {
            self.switch_video_sound();
        } else if back {
            self.close_video();
        }
        rect
    }

    /// 2.57: the address of the playing song's own video, when a stage can show it (a video file is
    /// the add-on's to draw: its picture may lie behind the shapes).
    fn stage_video_url(&self) -> Option<(String, String)> {
        let path = &self.now.as_ref()?.path;
        let url = self.state.video_urls.get(path).filter(|_| self.video_file(path).is_none())?;
        (crate::webview::available() && videolink::video(url) != Video::Page).then(|| (path.clone(), url.clone()))
    }

    /// 2.57: what an add-on's stage is told of that video (`addonstage::Moment::video`).
    pub(crate) fn stage_video_state(&self) -> &'static str {
        let Some((path, _)) = self.stage_video_url() else { return "none" };
        match self.video_win.as_ref().filter(|w| w.path == path && w.file.is_none()) {
            _ if self.video_failed.as_ref() == Some(&path) => "failed",
            Some(w) if w.unseen() => "ready",
            Some(w) if w.runs => "shown",
            Some(_) => "loading",
            None => "ready",
        }
    }

    /// 2.57: that video in its place on the stage, without its sound; the one the user watched
    /// before goes on there and is back where it was after the stage.
    pub(crate) fn stage_video(&mut self, ui: &Ui, rect: Rect) {
        let Some((path, url)) = self.stage_video_url().filter(|(path, _)| self.video_failed.as_ref() != Some(path)) else { return };
        if rect.height() < LEAST || !ui.clip_rect().contains_rect(rect) {
            return;
        }
        if self.video_win.as_ref().is_none_or(|w| w.path != path || w.url != url || w.place != Where::Cover) {
            self.show_video(&path, &url, None, Where::Cover);
            if let Some(w) = &mut self.video_win {
                w.staged = true;
            }
        }
        self.hear_video(false);
        let Some(w) = &mut self.video_win else { return };
        (w.in_place, w.corner, w.layer, w.page) = (ui.ctx().cumulative_pass_nr(), false, ui.layer_id(), Some(rect));
        w.paint(ui, rect);
        if w.runs || w.unseen() || !w.told.is_some_and(|(song, _)| song.playing) {
            w.waits = Instant::now();
        } else if w.waits.elapsed() > PATIENCE {
            realhires::applog::warning("browser", &format!("the video {url} did not begin to play on the add-on's screen"));
            self.stage_video_fails();
        }
    }

    /// The stage goes on without it.
    fn stage_video_fails(&mut self) {
        self.video_failed = self.video_win.as_ref().map(|w| w.path.clone());
        self.close_video();
    }

    /// The stage is closed.
    pub(crate) fn stage_video_over(&mut self) {
        self.video_failed = None;
        if self.video_win.as_ref().is_some_and(|w| w.staged) {
            self.close_video();
        }
    }

    /// The cover comes back, and the song is heard.
    pub fn close_video(&mut self) {
        self.give_song_its_sound();
        let Some(w) = self.video_win.take() else { return };
        w.give_back_keyboard();
        self.lyrics_wide |= w.lyrics_only;
        if w.full && self.full_screen.is_none() {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        self.ctx.request_repaint();
    }

    /// After each frame: whether the page can be seen, and (with the window of the system) the
    /// view made, put in its place or hidden.
    pub fn place_video(&mut self, ctx: &egui::Context, _window: Option<&eframe::Frame>) {
        self.video_tick(ctx);
        let Some(w) = self.video_win.as_mut() else { return };
        let page = w.page.take();
        let covers = page.is_some_and(|r| covered(ctx, w.layer, r));
        if covers != w.covered {
            w.covered = covers;
            ctx.request_repaint();
        }
        if covers {
            // (a menu that closes is still counted for one frame)
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // out of sight for more than a frame, the video pauses, and the song is heard (YouTube does
        // not allow a video to play on unseen)
        let left = page.is_none() && !w.full;
        w.away = if left { w.away.saturating_add(1) } else { 0 };
        if left && w.away < 3 {
            ctx.request_repaint();
        }
        if w.away == 2 {
            if w.file.is_some() {
                // (nothing is read until it is seen again)
                w.file = Some(VideoFile::open(ctx, &w.url));
            }
            self.video_tick(ctx);
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(window) = _window {
            let Some(w) = self.video_win.as_mut().filter(|w| w.file.is_none()) else { return };
            let k = ctx.pixels_per_point();
            let page = if w.full { Some(ctx.viewport_rect()) } else { page.filter(|_| !covers) };
            let zoom = match page {
                Some(r) if w.place != Where::Window && w.is_page() && !w.full => (r.width() / PAGE_WIDTH).clamp(0.5, 1.0) as f64,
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
                    if ctx.input(|i| i.pointer.any_pressed()) {
                        v.give_back_keyboard(); // (a click on the player, not on the page)
                    }
                }
                (None, Some(place)) => {
                    let data = realhires::store::data_dir().join("webview");
                    // (opening the view waits for WebView2's own programs, and holds the window for
                    // as long, so they start beside it; the place says meanwhile that it loads)
                    #[cfg(windows)]
                    {
                        let ctx = ctx.clone();
                        let start = w.start.get_or_insert_with(|| crate::webview::Start::new(&data, Box::new(move || ctx.request_repaint())));
                        if !start.done() {
                            return;
                        }
                    }
                    let open_link: fn(&str) = |url| {
                        let _ = crate::web::open_url(url);
                    };
                    let (tell, repaint) = (w.tell.clone(), ctx.clone());
                    let tell = Box::new(move |said| {
                        let _ = tell.send(Heard::Said(said));
                        repaint.request_repaint();
                    });
                    match crate::webview::View::open(window, &w.shown(), place, &data, open_link, tell) {
                        Ok(v) => {
                            (w.view, w.waits) = (Some(v), Instant::now());
                            #[cfg(windows)]
                            {
                                w.start = None;
                            }
                        }
                        Err(e) => {
                            if self.addons.stage.is_some() {
                                realhires::applog::warning("browser", &format!("the video could not be shown on the add-on's screen: {e}"));
                                return self.stage_video_fails();
                            }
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
            Video::YouTube { id, start } if self.place != Where::Window => {
                let start = start + self.from; // (2.57: where the song is)
                if self.refused {
                    Show::Address(videolink::youtube_page(&id, start))
                } else {
                    Show::Page(own_page(&id, start))
                }
            }
            _ => Show::Address(self.url.clone()),
        }
    }

    /// Whether the view is still to come, because WebView2's own programs start first.
    fn starts(&self) -> bool {
        #[cfg(windows)]
        return self.start.is_some();
        #[cfg(not(windows))]
        false
    }

    /// 2.57: opens the page (again), where the song is now (`from`).
    pub(crate) fn show_again(&mut self, from: f64) {
        (self.from, self.told, self.runs, self.waits) = (from.max(0.0) as u32, None, false, Instant::now());
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(v) = &self.view {
            v.show(&self.shown());
        }
    }

    pub(crate) fn give_back_keyboard(&self) {
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(v) = &self.view {
            v.give_back_keyboard();
        }
    }

    /// 2.57: the second of the video at which the song begins, as its address says.
    pub(crate) fn start(&self) -> u32 {
        let url = if self.place == Where::Window { self.address() } else { self.url.clone() };
        match videolink::video(&url) {
            Video::YouTube { start, .. } if self.file.is_none() => start,
            _ => 0,
        }
    }

    /// 2.57: whether its place was not drawn lately.
    pub(crate) fn unseen(&self) -> bool {
        self.away >= 2
    }

    /// 2.57: whether a video was chosen (the window opens with a search).
    pub(crate) fn chosen(&self) -> bool {
        self.place != Where::Window || videolink::video(&self.address()) != Video::Page
    }

    /// The height of its place for each point of width: a video is 16:9, a page has something above
    /// and below it too, and a file says its own.
    fn shape(&self) -> f32 {
        match self.file.as_ref().map(|f| f.shape()) {
            Some(Some(s)) if s.x > 0.0 => (s.y / s.x).clamp(0.2, 2.0),
            None if self.is_page() => 0.72,
            _ => 9.0 / 16.0,
        }
    }

    /// 2.57: what is in the video's place: its file's picture, or black until the page lies over it.
    fn paint(&mut self, ui: &Ui, rect: Rect) {
        let (mut at, playing) = self.told.map_or((0.0, false), |(f, when)| (f.at + if f.playing { when.elapsed().as_secs_f64() } else { 0.0 }, f.playing));
        if let Some(heard) = self.voice.as_ref().and_then(|v| v.position()) {
            at = heard;
        }
        let Some(file) = &mut self.file else { return paint_place(ui, rect, self) };
        ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
        let k = ui.ctx().pixels_per_point();
        let size = [(rect.width() * k).round() as u32, (rect.height() * k).round() as u32];
        if let Some((texture, own)) = file.show(at, playing, size) {
            let by = (rect.width() / own.x.max(1.0)).min(rect.height() / own.y.max(1.0));
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture, Rect::from_center_size(rect.center(), own * by), whole, Color32::WHITE);
        } else if let Some(why) = file.failed() {
            let font = egui::TextStyle::Body.resolve(ui.style());
            let text = ui.painter().layout(why, font, Color32::from_gray(160), rect.width() - 32.0);
            ui.painter().galley(rect.center() - text.size() / 2.0, text, Color32::from_gray(160));
        }
    }

    /// Whether a whole page is shown, not only the video.
    fn is_page(&self) -> bool {
        self.file.is_none() && (self.refused || videolink::video(&self.url) == Video::Page)
    }

    /// Where the video is heard, when that is not where the songs are (`chosen` in Settings).
    fn output_note(&self, chosen: &str) -> Option<String> {
        if !self.sound || self.file.is_some() {
            return None; // (2.57: a file's sound goes where the songs' does)
        }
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
