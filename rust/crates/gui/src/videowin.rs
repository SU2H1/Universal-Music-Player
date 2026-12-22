//! The Music Video window (issue #13 item 31, the user's choice of 2026-12-13: the video inside
//! the player on Windows and macOS, the browser on Linux).  Watch Music Video opens it with the
//! song's own video or the YouTube search (`Player::music_video_url()`), and the song playing
//! pauses; it stays paused when the window is closed.  Open in Browser hands the page over.
//!
//! The page itself is a view of the system (`webview.rs`) that lies over everything the player
//! draws, so `place_video()`, which runs after each frame, puts it exactly over the window's
//! content and hides it while anything of the player lies in front (`covered()`: a menu, a
//! tooltip, another window) or the window was not drawn (Who's Listening?).  When the view cannot
//! be made, the page opens in the browser and the log says why.

use egui::{Align2, Color32, LayerId, Order, Rect, RichText};
use realhires::i18n::tr_name;
use realhires::tr;

use crate::look::Palette;
use crate::player::Player;

/// The Music Video window while it is open.
pub struct VideoWindow {
    /// the song's title, under the window's own
    pub song: String,
    pub url: String,
    /// where the page goes, when the window was drawn this frame
    pub page: Option<Rect>,
    /// whether something of the player lies over the page
    pub covered: bool,
    #[cfg(any(windows, target_os = "macos"))]
    view: Option<crate::webview::View>,
}

fn window_id() -> egui::Id {
    egui::Id::unique("player-video-window")
}

/// Whether anything drawn in front of `layer` touches `page`.
pub fn covered(ctx: &egui::Context, layer: LayerId, page: Rect) -> bool {
    ctx.memory(|m| {
        let above = m.layer_ids().skip_while(|l| *l != layer).skip(1);
        above
            .filter(|l| l.order != Order::Debug && m.areas().is_visible(l))
            .filter_map(|l| m.area_rect(l.id))
            .any(|r| r.is_positive() && r.intersects(page))
    })
}

impl Player {
    /// Show `url`, the video of the song at `path`, in the Music Video window.
    pub fn open_video(&mut self, path: &str, url: &str) {
        let song = self.lib.track(path).map(|t| tr!("{title} — {artist}", title = t.display_title(), artist = tr_name(&t.display_artist()))).unwrap_or_default();
        if self.is_playing() {
            self.toggle_play();
        }
        match self.video_win.as_mut() {
            Some(w) => {
                w.song = song;
                w.url = url.to_string();
                #[cfg(any(windows, target_os = "macos"))]
                if let Some(v) = &w.view {
                    v.go_to(url);
                }
            }
            None => {
                self.video_win = Some(VideoWindow {
                    song,
                    url: url.to_string(),
                    page: None,
                    covered: false,
                    #[cfg(any(windows, target_os = "macos"))]
                    view: None,
                })
            }
        }
    }

    /// The window: the song, Open in Browser, and the page's place under them.
    pub fn video_window(&mut self, ctx: &egui::Context, pal: &Palette) {
        let Some(w) = self.video_win.as_mut() else { return };
        let screen = ctx.content_rect();
        let mut open = true;
        let mut browser = false;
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
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(&w.song).color(pal.secondary)).truncate());
                        });
                    });
                });
                ui.add_space(4.0);
                let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
                ui.painter().rect_filled(rect, 0.0, Color32::BLACK);
                if w.covered {
                    // (seen only beside what covers it)
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        tr!("The video is shown again once nothing lies over it."),
                        egui::TextStyle::Body.resolve(ui.style()),
                        Color32::from_gray(160),
                    );
                }
                w.page = Some(rect);
            });
        if browser {
            let url = w.address();
            self.close_video();
            self.open_in_browser(&url);
        } else if !open {
            self.close_video();
        }
    }

    pub fn close_video(&mut self) {
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(v) = self.video_win.as_ref().and_then(|w| w.view.as_ref()) {
            v.give_back_keyboard();
        }
        self.video_win = None;
    }

    /// After each frame: whether the page can be seen, and (with the window of the system) the
    /// view made, put in its place or hidden.
    pub fn place_video(&mut self, ctx: &egui::Context, _window: Option<&eframe::Frame>) {
        let Some(w) = self.video_win.as_mut() else { return };
        let page = w.page.take();
        let covers = page.is_some_and(|r| covered(ctx, LayerId::new(Order::Middle, window_id()), r));
        if covers != w.covered {
            w.covered = covers;
            ctx.request_repaint();
        }
        if covers {
            // (a menu that closes is still counted for one frame)
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(window) = _window {
            let k = ctx.pixels_per_point();
            let place = page.filter(|_| !covers).map(|r| {
                let (a, b) = ((r.min.to_vec2() * k).round(), (r.max.to_vec2() * k).round());
                [a.x as i32, a.y as i32, (b.x - a.x) as i32, (b.y - a.y) as i32]
            });
            match (&mut w.view, place) {
                (Some(v), place) => {
                    v.place(place);
                    if ctx.input(|i| i.pointer.any_pressed()) {
                        v.give_back_keyboard(); // (a click on the player, not on the page)
                    }
                }
                (None, Some(place)) => {
                    let data = realhires::store::data_dir().join("webview");
                    let open_link: fn(&str) = |url| {
                        let _ = crate::web::open_url(url);
                    };
                    match crate::webview::View::open(window, &w.url, place, &data, open_link) {
                        Ok(v) => w.view = Some(v),
                        Err(e) => {
                            realhires::applog::warning("browser", &format!("the video could not be shown in the player, so it opens in the browser: {e}"));
                            let url = w.url.clone();
                            self.video_win = None;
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
    /// The page shown now (a video chosen from the search), for Open in Browser.
    fn address(&self) -> String {
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(a) = self.view.as_ref().and_then(|v| v.address()) {
            return a;
        }
        self.url.clone()
    }
}
