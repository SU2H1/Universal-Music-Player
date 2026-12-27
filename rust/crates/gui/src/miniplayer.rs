//! 2.41 (the user's ask of 2026-12-22, "Desktop mini player: a small window that stays on top,
//! with the cover, controls and the current lyric line"): the mini player, in every theme and
//! layout.
//!
//! A button on the playback bar (where there is room for it: `bar_has_room()`), one beside Now
//! Playing's Full screen and one in the full-screen player open and close it. It is a window of
//! its own without a title bar (a drag anywhere on it that is not a control moves it), drawn in
//! the theme's colours: the cover, the title and the artists, Previous, Play/Pause and Next, the
//! position (a click or a drag seeks), and under them the lyric line being sung.
//!
//! It is an egui *deferred* viewport: it paints by itself, only when it has something new to
//! show, so scrolling the big window costs what it did. Its callback cannot reach the player, so
//! the two share a `Shared` behind a mutex: `Player::mini_tick()` writes what is shown (`View`)
//! and carries out what was clicked (`Ask`), and `draw()` reads the one and leaves the other. The
//! position and the lyric line move on from the last `View` without asking the player.
//!
//! The big window may be minimised meanwhile: eframe then calls `Player::logic()`, and
//! `Player::ui()` too, since a child of the hidden window is visible; `ui()` only shows the
//! mini player again then (`mini_alone()`), because a viewport not shown in a pass is closed.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, CornerRadius, IconData, Pos2, Rect, Sense, Stroke, Ui, Vec2, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId};
use realhires::tr;

use crate::fullscreen::icon_at;
use crate::icons::Icon;
use crate::look::{self, Palette};
use crate::player::{Player, ShownLyrics};

/// The window's size, in points.
pub const SIZE: Vec2 = vec2(380.0, 152.0);
/// How far from the big window's bottom right corner it opens the first time.
const INSET: f32 = 24.0;
/// The playback bar's height, when it is at the bottom.
const BAR: f32 = 70.0;
/// A position this far (in seconds) from where the last one had got to is a jump: shown at once.
const JUMP: f64 = 0.4;
/// While a song plays the position is painted this often.
const STEP: Duration = Duration::from_millis(250);

/// The window's id: another text size (egui's zoom) is another window, since one that is open
/// keeps its size in pixels.
pub fn id(zoom: f32) -> ViewportId {
    ViewportId::from_hash_of(("mini-player", (zoom * 100.0).round() as i32))
}

/// Brings the big window up, also from the taskbar.
pub fn show_window(ctx: &egui::Context) {
    for c in [ViewportCommand::Visible(true), ViewportCommand::Minimized(false), ViewportCommand::Focus] {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, c);
    }
}

/// What a click or a key in the mini player asks of the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Toggle,
    Previous,
    Next,
    /// seconds from the song's start
    Seek(f64),
    ShowPlayer,
    Close,
}

/// The lyrics of the song shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum MiniLyrics {
    #[default]
    None,
    Synced(Vec<(u32, String)>),
    /// without times, so no line of them can be the current one
    Plain,
    Instrumental,
}

/// What the mini player shows.
#[derive(Clone)]
pub struct View {
    pub song: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub duration: f64,
    pub cover: Option<egui::TextureHandle>,
    pub lyrics: MiniLyrics,
    /// the position at `at`; it moves on from there while `playing`
    pub position: f64,
    pub at: Instant,
    pub pal: Option<Palette>,
}

impl Default for View {
    fn default() -> View {
        View {
            song: false,
            playing: false,
            title: String::new(),
            artist: String::new(),
            duration: 0.0,
            cover: None,
            lyrics: MiniLyrics::None,
            position: 0.0,
            at: Instant::now(),
            pal: None,
        }
    }
}

impl View {
    /// Where the song is now.
    pub fn position_now(&self) -> f64 {
        let p = if self.playing { self.position + self.at.elapsed().as_secs_f64() } else { self.position };
        if self.duration > 0.0 {
            p.clamp(0.0, self.duration)
        } else {
            p.max(0.0)
        }
    }

    /// Whether `new` looks different from this (its position moving on by itself does not).
    fn differs(&self, new: &View) -> bool {
        self.song != new.song
            || self.playing != new.playing
            || self.title != new.title
            || self.artist != new.artist
            || self.duration != new.duration
            || self.cover.as_ref().map(|t| t.id()) != new.cover.as_ref().map(|t| t.id())
            || self.pal != new.pal
            || self.lyrics != new.lyrics
            || (self.position_now() - new.position_now()).abs() > JUMP
    }
}

/// The line shown under the controls at `pos` seconds, and whether it is being sung (else it is
/// drawn fainter: the first line before the song reaches it, or why there is none); with synced
/// lyrics also how long it stays.
pub fn line_at(lyrics: &MiniLyrics, pos: f64) -> (String, bool, Option<Duration>) {
    match lyrics {
        MiniLyrics::None => (tr!("This song has no lyrics").to_string(), false, None),
        MiniLyrics::Plain => (tr!("This song's lyrics are not synced").to_string(), false, None),
        MiniLyrics::Instrumental => (tr!("Instrumental").to_string(), false, None),
        MiniLyrics::Synced(lines) => {
            let ms = (pos * 1000.0) as u32;
            let cur = lines.iter().rposition(|(t, _)| *t <= ms);
            let next = lines.get(cur.map_or(0, |i| i + 1)).map(|(t, _)| Duration::from_millis(u64::from(t.saturating_sub(ms)) + 1));
            let text = lines.get(cur.unwrap_or(0)).map(|(_, t)| t.trim()).unwrap_or_default();
            (if text.is_empty() { "…".to_string() } else { text.to_string() }, cur.is_some(), next)
        }
    }
}

/// Where the mini player drew its parts last (tests click them).
#[derive(Default, Clone, Debug)]
pub struct Hits {
    pub cover: Option<Rect>,
    pub seek: Option<Rect>,
    /// "previous", "play", "next", "show", "close"
    pub buttons: Vec<(&'static str, Rect)>,
    pub line: Option<(String, Rect)>,
}

#[derive(Default)]
struct Shared {
    view: View,
    asks: Vec<Ask>,
    /// where the window is on the screen
    at: Option<Pos2>,
    hits: Hits,
}

/// The mini player's side in the player (`Player::mini`).
#[derive(Default)]
pub struct Mini {
    pub open: bool,
    /// where it opened, or None where the system chooses; the same as long as it is open, since
    /// another place in the builder would move the window back there
    at: Option<Pos2>,
    /// egui's zoom when it was shown last (Settings' text size)
    zoom: f32,
    /// it was shown in a pass before (a viewport not made yet cannot be asked to repaint)
    shown: bool,
    /// the app's logo as it was when the window opened: egui compares the `Arc`, so it is one
    /// for as long as the window is open
    icon: Option<Arc<IconData>>,
    shared: Arc<Mutex<Shared>>,
    /// where the buttons that open it were drawn last (tests)
    pub bar: Option<Rect>,
    pub now_playing: Option<Rect>,
}

fn lock(s: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the playback bar has room for the mini player's button: `left` points beside the
/// transport, of which the other buttons take `fixed`. In a narrow window (1024 points) the
/// button would push the others over the LCD; Now Playing's is always there.
pub fn bar_has_room(left: f32, fixed: f32) -> bool {
    left - 16.0 - 180.0 - fixed - 32.0 >= 96.0
}

/// The mini player, filling `rect`; what was asked of the player, and where its parts are.
fn draw(ui: &mut Ui, rect: Rect, view: &View, own_window: bool) -> (Vec<Ask>, Hits) {
    let pal = look::current(ui.ctx());
    let mut asks = vec![];
    let mut hits = Hits::default();
    let p = ui.painter().clone();
    p.rect(rect, CornerRadius::ZERO, pal.sidebar, Stroke::new(1.0, pal.separator), egui::StrokeKind::Inside);
    // under everything else: a drag moves the window
    let ground = ui.interact(rect, ui.scope_id().with("mini-ground"), Sense::drag());
    if own_window && ground.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }

    // ---- the cover, a click shows the big window ----
    let cover = Rect::from_min_size(rect.min + vec2(12.0, 12.0), vec2(88.0, 88.0));
    crate::player::cover(&p, cover, view.cover.as_ref(), &view.title, 6);
    let r = ui.interact(cover, ui.scope_id().with("mini-cover"), Sense::click());
    hits.cover = Some(cover);
    if r.on_hover_text(tr!("Show the player")).clicked() {
        asks.push(Ask::ShowPlayer);
    }

    // ---- the top right: show the big window, close ----
    let left = cover.right() + 12.0;
    let right = rect.right() - 12.0;
    let close = Rect::from_min_size(pos2(rect.right() - 30.0, rect.top() + 6.0), vec2(24.0, 24.0));
    let show = close.translate(vec2(-26.0, 0.0));
    hits.buttons.push(("close", close));
    hits.buttons.push(("show", show));
    if icon_at(ui, close, Icon::Close, false, true, tr!("Close the mini player"), "mini-close").clicked() {
        asks.push(Ask::Close);
    }
    if icon_at(ui, show, Icon::Expand, false, true, tr!("Show the player"), "mini-show").clicked() {
        asks.push(Ask::ShowPlayer);
    }

    // ---- the title and the artists ----
    let room = show.left() - 6.0 - left;
    if view.song {
        let g = crate::pages::elided(ui, &view.title, look::title(13.5), pal.text, room);
        p.galley(pos2(left, rect.top() + 10.0), g, pal.text);
        let g = crate::pages::elided(ui, &view.artist, look::text(12.0), pal.secondary, right - left);
        p.galley(pos2(left, rect.top() + 30.0), g, pal.secondary);
    } else {
        let g = crate::pages::elided(ui, tr!("Nothing is playing"), look::title(13.5), pal.secondary, room);
        p.galley(pos2(left, rect.top() + 10.0), g, pal.secondary);
    }

    // ---- Previous, Play/Pause, Next ----
    let mid = pos2((left + right) / 2.0, rect.top() + 66.0);
    let play_icon = if view.playing { Icon::Pause } else { Icon::Play };
    let play_tip = if view.playing { tr!("Pause") } else { tr!("Play") };
    for (name, dx, size, icon, enabled, tip, ask) in [
        ("previous", -44.0, 30.0, Icon::Previous, view.song, tr!("Previous"), Ask::Previous),
        ("play", 0.0, 36.0, play_icon, true, play_tip, Ask::Toggle),
        ("next", 44.0, 30.0, Icon::Next, view.song, tr!("Next"), Ask::Next),
    ] {
        let r = Rect::from_center_size(mid + vec2(dx, 0.0), vec2(size, size));
        hits.buttons.push((name, r));
        if icon_at(ui, r, icon, false, enabled, tip, name).clicked() && enabled {
            asks.push(ask);
        }
    }

    // ---- the position ----
    let pos = view.position_now();
    let bar = Rect::from_min_max(pos2(left + 36.0, rect.top() + 92.0), pos2(right - 40.0, rect.top() + 96.0));
    let sense = if view.song { Sense::click_and_drag() } else { Sense::hover() };
    let r = ui.interact(bar.expand2(vec2(0.0, 6.0)), ui.scope_id().with("mini-seek"), sense);
    hits.seek = Some(bar);
    let mut frac = if view.duration > 0.0 { (pos / view.duration).clamp(0.0, 1.0) } else { 0.0 };
    if r.dragged() || r.drag_stopped() || r.clicked() {
        if let Some(q) = r.interact_pointer_pos() {
            frac = f64::from(((q.x - bar.left()) / bar.width()).clamp(0.0, 1.0));
        }
    }
    p.rect_filled(bar, CornerRadius::same(2), pal.separator);
    let x = bar.left() + bar.width() * frac as f32;
    p.rect_filled(Rect::from_min_max(bar.min, pos2(x, bar.bottom())), CornerRadius::same(2), pal.secondary);
    if view.song {
        if r.hovered() || r.dragged() {
            p.circle_filled(pos2(x, bar.center().y), 5.0, pal.text);
        }
        let at = frac * view.duration;
        if (r.drag_stopped() || r.clicked()) && view.duration > 0.0 {
            asks.push(Ask::Seek(at));
        }
        let font = look::text(10.0);
        p.text(pos2(bar.left() - 6.0, bar.center().y), Align2::RIGHT_CENTER, crate::player::fmt_time(at), font.clone(), pal.secondary);
        p.text(pos2(bar.right() + 6.0, bar.center().y), Align2::LEFT_CENTER, format!("-{}", crate::player::fmt_time((view.duration - at).max(0.0))), font, pal.secondary);
    }

    // ---- the lyric line, on one or two rows ----
    let strip = Rect::from_min_max(pos2(rect.left() + 12.0, cover.bottom() + 6.0), pos2(right, rect.bottom() - 6.0));
    let mut wait = view.playing.then_some(STEP);
    if view.song {
        let (text, sung, stays) = line_at(&view.lyrics, pos);
        if view.playing {
            wait = wait.map(|w| stays.map_or(w, |s| s.min(w)));
        }
        let (font, colour) = if sung { (look::title(14.0), pal.text) } else { (look::text(12.5), pal.secondary) };
        let mut job = egui::text::LayoutJob::single_section(text.clone(), egui::TextFormat::simple(font, colour));
        job.wrap = egui::text::TextWrapping { max_width: strip.width(), max_rows: 2, break_anywhere: false, overflow_character: Some('…') };
        job.halign = egui::Align::Center;
        let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let at = pos2(strip.center().x, strip.center().y - g.size().y / 2.0);
        hits.line = Some((text, g.rect.translate(at.to_vec2())));
        ui.painter_at(strip).galley(at, g, colour);
    }

    // ---- the keys of the big window, while this one has the keyboard ----
    if own_window && ui.ctx().memory(|m| m.focused().is_none()) {
        let (space, next, previous) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.modifiers.command && i.key_pressed(egui::Key::ArrowRight),
                i.modifiers.command && i.key_pressed(egui::Key::ArrowLeft),
            )
        });
        for (pressed, ask) in [(space, Ask::Toggle), (next && view.song, Ask::Next), (previous && view.song, Ask::Previous)] {
            if pressed {
                asks.push(ask);
            }
        }
    }
    if let Some(w) = wait {
        ui.ctx().request_repaint_after(w);
    }
    (asks, hits)
}

/// The mini player's own pass.
fn show(ui: &mut Ui, class: ViewportClass, shared: &Mutex<Shared>) {
    let own_window = class != ViewportClass::EmbeddedWindow;
    let view = lock(shared).view.clone();
    let rect = if own_window { ui.max_rect() } else { ui.allocate_exact_size(SIZE, Sense::hover()).0 };
    let (mut asks, hits) = draw(ui, rect, &view, own_window);
    let mut s = lock(shared);
    if own_window {
        let (close, at) = ui.input(|i| (i.viewport().close_requested(), i.viewport().outer_rect.map(|r| r.min)));
        if close {
            asks.push(Ask::Close); // Alt+F4 and the like
        }
        s.at = at.or(s.at);
    }
    for a in &asks {
        if let Ask::Seek(to) = a {
            // shown there at once, not where the song was until the player has jumped
            s.view.position = *to;
            s.view.at = Instant::now();
        }
    }
    s.hits = hits;
    let asked = !asks.is_empty();
    s.asks.extend(asks);
    drop(s);
    if asked {
        ui.ctx().request_repaint_of(ViewportId::ROOT);
    }
}

impl Player {
    /// The buttons that open the mini player, and its own Close.
    pub fn toggle_mini(&mut self) {
        self.mini.open = !self.mini.open;
        self.mini.shown = false;
        if self.mini.open {
            let window = self.ctx.input(|i| i.viewport().outer_rect);
            let mut s = lock(&self.mini.shared);
            s.asks.clear();
            // where it was last, else in the big window's bottom right corner, so on its screen
            // (above the playback bar, whose button closes it again)
            let up = if self.state.layout.bar_bottom() { BAR } else { 0.0 };
            self.mini.at = s.at.or_else(|| window.map(|w| (w.max - SIZE - vec2(INSET, INSET + up)).max(w.min)));
            drop(s);
            self.mini.icon = crate::applogo::icon().map(Arc::new);
        }
        self.ctx.request_repaint();
    }

    /// The button that opens it, at `rect` (Now Playing's and the full-screen player's).
    pub(crate) fn mini_button_at(&mut self, ui: &mut Ui, rect: Rect, id: &str) {
        if icon_at(ui, rect, Icon::MiniPlayer, self.mini.open, true, tr!("Mini player"), id).clicked() {
            self.toggle_mini();
        }
    }

    /// What the mini player shows now.
    fn mini_view(&mut self, ctx: &egui::Context) -> View {
        let pal = Some(look::current(ctx));
        let Some((path, active)) = self.now.as_ref().map(|n| (n.path.clone(), n.active)) else {
            return View { pal, ..Default::default() };
        };
        let track = self.lib.track(&path).cloned().unwrap_or_else(|| realhires::musiclib::Track { path: path.clone(), ..Default::default() });
        let paths: Vec<String> = self.lib.album_of(&path).map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).unwrap_or_else(|| vec![path.clone()]);
        let cover = self.covers.get(&track.song().album_key(), &paths);
        let lyrics = match self.lyrics_of_now() {
            None => MiniLyrics::None,
            Some(ShownLyrics::Synced(lines)) => MiniLyrics::Synced(lines),
            Some(ShownLyrics::Plain(_)) => MiniLyrics::Plain,
            Some(ShownLyrics::Instrumental) => MiniLyrics::Instrumental,
        };
        View {
            song: true,
            playing: self.is_playing(),
            title: track.display_title(),
            artist: realhires::i18n::tr_name(&track.display_artist()).to_string(),
            duration: track.duration.max(0.0),
            cover,
            lyrics,
            position: if active { self.engine.position().unwrap_or(0.0) } else { 0.0 },
            at: Instant::now(),
            pal,
        }
    }

    /// Carries out what was clicked in the mini player and tells it what plays; from `ui()`, and
    /// from `logic()` while the big window is hidden.
    pub(crate) fn mini_tick(&mut self, ctx: &egui::Context) {
        if !self.mini.open {
            return;
        }
        let asks = std::mem::take(&mut lock(&self.mini.shared).asks);
        for a in asks {
            match a {
                Ask::Toggle => self.toggle_play(),
                Ask::Previous => self.previous(),
                Ask::Next => self.next(),
                Ask::Seek(to) => self.seek(to),
                Ask::ShowPlayer => show_window(ctx),
                Ask::Close => {
                    self.toggle_mini();
                    return;
                }
            }
        }
        let new = self.mini_view(ctx);
        let mut s = lock(&self.mini.shared);
        let changed = s.view.differs(&new);
        s.view = new;
        drop(s);
        if changed && self.mini.shown && !ctx.embed_viewports() {
            ctx.request_repaint_of(id(self.mini.zoom));
        }
    }

    /// Shows the mini player: every pass of the big window while it is open.
    pub(crate) fn mini_show(&mut self, ctx: &egui::Context) {
        if !self.mini.open {
            return;
        }
        let zoom = ctx.zoom_factor();
        if self.mini.shown && zoom != self.mini.zoom {
            // another text size: the window made again at its new size, where it was
            let mut s = lock(&self.mini.shared);
            s.at = s.at.map(|p| (p.to_vec2() * (self.mini.zoom / zoom)).to_pos2());
            self.mini.at = s.at;
        }
        self.mini.zoom = zoom;
        let mut window = ViewportBuilder::default()
            .with_title(tr!("Mini player"))
            .with_inner_size(SIZE)
            .with_min_inner_size(SIZE)
            .with_max_inner_size(SIZE)
            .with_resizable(false)
            .with_decorations(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_drag_and_drop(false);
        if let Some(at) = self.mini.at {
            window = window.with_position(at);
        }
        if let Some(i) = &self.mini.icon {
            window = window.with_icon(i.clone());
        }
        // Wayland shows the icon of the menu entry with this name (`main.rs` does the same)
        #[cfg(target_os = "linux")]
        {
            window = window.with_app_id(crate::applogo::DESKTOP_ID);
        }
        let shared = self.mini.shared.clone();
        ctx.show_viewport_deferred(id(zoom), window, move |ui, class| show(ui, class, &shared));
        self.mini.shown = true;
    }

    /// Whether only the mini player is on the screen: the big window is hidden, and its pass is
    /// run by eframe for its visible child alone (`logic()` has done the playback's work).
    pub(crate) fn mini_alone(&self, ctx: &egui::Context) -> bool {
        self.mini.open && ctx.input(|i| i.viewport().visible()) == Some(false)
    }

    #[cfg(test)]
    pub fn mini_hits(&self) -> Hits {
        lock(&self.mini.shared).hits.clone()
    }
}
