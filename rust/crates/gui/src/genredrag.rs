//! Dragging a genre onto another to merge them (2.5, `docs/player-spec.md` → "10.
//! Genres: drag one onto another to merge"), as apps are merged into a folder on
//! a phone.
//!
//! The Genres page's cards sense drags (`pages.rs group_card()` asks
//! `Player::genre_card()` what to draw).  A press with the primary button becomes
//! a drag once the pointer has moved `DRAG_START` pixels: a translucent copy of
//! the card's cover follows the pointer (with a badge saying how many genres are
//! dragged when it is one of several selected ones), and the card under the
//! pointer shows that it will take them: a ring in the accent colour and its
//! cover drawn 6 % larger (`target_painter()` lets it reach past the grid's edges into
//! the page's margins).  Letting go there opens the Merge dialog of 2.3 with
//! all of them chosen and the target's name filled in; letting go anywhere else,
//! or Esc, does nothing.  Near the grid's top or bottom edge (`EDGE` pixels) the
//! grid scrolls along, and the wheel scrolls it as always.  A press that never
//! becomes a drag is the click it always was.  2.6 (1t): the folder card of the songs
//! without a genre, last on the page, can be dragged onto a genre (its songs get that
//! genre, as with its Merge into…) but takes no genres itself.

use egui::{pos2, vec2, Color32, CornerRadius, Rect, Stroke, Ui};

use crate::look::{self, Palette};
use crate::player::Player;

/// Pixels the pointer must move before a press becomes a drag.
pub const DRAG_START: f32 = 5.0;
/// Pixels from the grid's top or bottom edge where a drag scrolls it.
pub const EDGE: f32 = 40.0;
/// How far the grid scrolls per frame then.
const SCROLL_STEP: f32 = 14.0;
/// The ghost: the cover at this share of its size, and this opaque.
const GHOST_SIZE: f32 = 0.8;
const GHOST_ALPHA: f32 = 0.72;
/// The target's cover is drawn this much larger.
pub const GROW: f32 = 1.06;

/// How far the target's enlarged cover may reach past the grid's left, right and top
/// edges (the page's margins and the space under its title leave that much room).
const TARGET_ROOM: f32 = 16.0;

/// A painter for the enlarged cover of the card `cover` (its picture's place): clipped to
/// the grid's view grown by `TARGET_ROOM`, upwards only when the card is not scrolled
/// under the page's title (then it is clipped there, as the cards are).
pub fn target_painter(ui: &Ui, cover: Rect) -> egui::Painter {
    let view = ui.clip_rect();
    let top = if cover.top() >= view.top() - 0.5 { view.top() - TARGET_ROOM } else { view.top() };
    let mut painter = ui.painter().clone();
    painter.set_clip_rect(Rect::from_min_max(pos2(view.left() - TARGET_ROOM, top), pos2(view.right() + TARGET_ROOM, view.bottom())));
    painter
}

/// The drag of genre cards (one per player; `names` is empty when nothing is dragged).
pub struct GenreDrag {
    /// what is dragged: "genres", or (2.6, 1o) "composers", "artists", "album_artists" or
    /// "albums" (whose names are album keys)
    pub kind: &'static str,
    /// the genres being dragged: the card pressed, or every selected genre when it is one of several
    pub names: Vec<String>,
    /// the card the press began on (its cover is the ghost)
    pub source: String,
    /// the genre that would take them (found while the grid is drawn)
    pub target: Option<String>,
    /// Esc ended the drag: nothing more until the button is let go
    cancelled: bool,
    /// the album covers of the source card (indices into the library's albums)
    albums: Vec<usize>,
    /// the source card is the folder of the songs without a genre (2.6, 1t): so is the ghost
    folder: bool,
    /// where the cards were drawn in the last frame: the name, the whole card, the cover as drawn
    pub cards: Vec<(String, Rect, Rect)>,
    /// where the ghost was drawn in the last frame, and the number on its badge (0: no badge)
    pub ghost: Option<(Rect, usize)>,
    /// the part of the page the grid shows (its scroll area), as drawn last
    pub view: Rect,
}

/// What a card of the Genres page is in this frame.
#[derive(Clone, Copy, Default)]
pub struct CardState {
    /// a drag is going on: no hover highlight, no click
    pub busy: bool,
    /// the dragged genres would be merged into this one: a ring, the cover 6 % larger
    pub target: bool,
}

impl Default for GenreDrag {
    fn default() -> Self {
        GenreDrag {
            kind: "genres",
            names: vec![],
            source: String::new(),
            target: None,
            cancelled: false,
            albums: vec![],
            folder: false,
            cards: vec![],
            ghost: None,
            view: Rect::NOTHING,
        }
    }
}

impl GenreDrag {
    pub fn dragging(&self) -> bool {
        !self.names.is_empty()
    }

    /// Before the grid is drawn: the cards and the target are found again.
    pub fn begin_frame(&mut self) {
        self.cards.clear();
        self.target = None;
        self.ghost = None;
    }

    /// End a drag without merging anything; true when one was going on.
    pub fn cancel(&mut self) -> bool {
        let was = self.dragging();
        self.names.clear();
        self.target = None;
        self.ghost = None;
        was
    }
}

impl Player {
    /// A card of the Genres page (`rect`: the whole card, `cover`: its picture): starts
    /// a drag when its press has moved far enough, and says whether the dragged genres
    /// would drop onto it.
    pub fn genre_card(&mut self, ui: &Ui, resp: &egui::Response, cover: Rect, kind: &'static str, name: &str, albums: &[usize]) -> CardState {
        let (origin, at, down) = ui.input(|i| (i.pointer.press_origin(), i.pointer.interact_pos(), i.pointer.primary_down()));
        let d = &mut self.genre_drag;
        // only the primary button drags, and only after the pointer has moved DRAG_START pixels;
        // never a finger on a phone, which scrolls the page and merges by choosing the cards and
        // Merge (the user's asks of 2026-12-13 and of 2026-12-14 on APK 1.1: "Why am I able to
        // move albums with touch")
        let phone = crate::phone::is_phone(ui.ctx());
        if !phone && !d.dragging() && !d.cancelled && down && resp.is_pointer_button_down_on() {
            if let (Some(o), Some(p)) = (origin, at) {
                if resp.rect.contains(o) && o.distance(p) >= DRAG_START {
                    // one of several selected genres: all of them
                    d.names = if self.group_selected.len() > 1 && self.group_selected.iter().any(|s| s == name) {
                        self.group_selected.clone()
                    } else {
                        vec![name.to_string()]
                    };
                    d.source = name.to_string();
                    d.kind = kind;
                    d.albums = albums.to_vec();
                    d.folder = crate::player::is_folder_group(kind, name);
                }
            }
        }
        // (after Esc the press still is no click: nothing happens until the button is let go)
        let busy = d.dragging() || d.cancelled;
        let dragged = busy && d.names.iter().any(|n| n == name);
        // 2.6 (1t): the folder of the songs without a genre takes no genres (a genre cannot
        // become "no genre"); dragged onto a genre it gives its songs that genre, as its
        // Merge into… does
        let takes = !crate::player::is_folder_group(kind, name);
        let target = d.dragging() && !dragged && takes && at.is_some_and(|p| resp.rect.contains(p) && ui.clip_rect().contains(p));
        if target {
            d.target = Some(name.to_string());
        }
        let shown = if target { cover.expand(cover.width() * (GROW - 1.0) / 2.0) } else { cover };
        d.cards.push((name.to_string(), resp.rect, shown));
        CardState { busy, target }
    }

    /// After the grid's cards, inside its scroll area: the ghost under the pointer, the
    /// scrolling near the edges, Esc, and the drop.
    pub fn genre_drag_frame(&mut self, ui: &mut Ui, pal: &Palette) {
        let (at, down, released) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down(), i.pointer.primary_released()));
        self.genre_drag.view = ui.clip_rect();
        if !self.genre_drag.dragging() {
            if !down && !released {
                self.genre_drag.cancelled = false;
            }
            return;
        }
        // Esc ends the drag (and nothing else: the selection stays)
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.genre_drag.cancel();
            self.genre_drag.cancelled = down;
            return;
        }
        if released || !down {
            let names = std::mem::take(&mut self.genre_drag.names);
            let target = self.genre_drag.target.take();
            self.genre_drag.cancel();
            if let Some(t) = target {
                self.merge_dragged(names, &t);
            }
            return;
        }
        if let Some(p) = at {
            let size = self.genre_drag.cards.first().map_or(180.0, |c| c.1.width()) * GHOST_SIZE;
            let rect = Rect::from_center_size(p, vec2(size, size));
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("genre-drag-ghost"));
            let painter = ui.ctx().layer_painter(layer);
            let albums = self.genre_drag.albums.clone();
            if self.genre_drag.folder {
                // the folder of the songs without a genre (2.6, 1t), translucent
                painter.rect_filled(rect, CornerRadius::same(8), pal.placeholder.gamma_multiply(GHOST_ALPHA));
                let icon = Rect::from_center_size(rect.center(), rect.size() * 0.4);
                crate::icons::paint(&painter, icon, crate::icons::Icon::Folder, pal.accent.gamma_multiply(GHOST_ALPHA));
            } else {
                self.ghost_mosaic(&painter, rect, &albums, pal);
            }
            painter.rect_stroke(rect, CornerRadius::same(8), Stroke::new(2.0, pal.accent.gamma_multiply(0.9)), egui::StrokeKind::Outside);
            let n = self.genre_drag.names.len();
            if n > 1 {
                // several selected genres are dragged together: how many
                let c = rect.right_top() + vec2(-4.0, 4.0);
                painter.circle(c, 13.0, pal.accent, Stroke::new(2.0, pal.bg));
                painter.text(c, egui::Align2::CENTER_CENTER, n.to_string(), look::title(13.0), pal.on_accent);
            }
            self.genre_drag.ghost = Some((rect, if n > 1 { n } else { 0 }));
            // near an edge the grid scrolls along
            let clip = ui.clip_rect();
            if p.y < clip.top() + EDGE {
                ui.scroll_with_delta_animation(vec2(0.0, SCROLL_STEP), egui::style::ScrollAnimation::none());
            } else if p.y > clip.bottom() - EDGE {
                ui.scroll_with_delta_animation(vec2(0.0, -SCROLL_STEP), egui::style::ScrollAnimation::none());
            }
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        ui.ctx().request_repaint();
    }

    /// Genres dropped onto another: the Merge dialog of 2.3 with all of them chosen and
    /// the name of the genre they were dropped onto filled in (the files are confirmed
    /// after it, as always).
    pub fn merge_dragged(&mut self, mut names: Vec<String>, onto: &str) {
        names.retain(|n| n != onto);
        if names.is_empty() || self.name_dialog.is_some() || self.confirm.is_some() {
            return;
        }
        names.push(onto.to_string());
        let kind = self.genre_drag.kind;
        // albums are named by their keys: the dialog is filled in with the album's title (1o)
        let onto = if kind == "albums" {
            self.lib.album_index.get(onto).map(|&i| self.lib.albums[i].title.clone()).unwrap_or_default()
        } else {
            onto.to_string()
        };
        self.ask_merge_groups(kind, names);
        if let Some(d) = self.name_dialog.as_mut() {
            if d.choices.iter().any(|c| *c == onto) {
                d.text = onto;
            }
        }
    }

    /// The ghost's picture: the card's mosaic (up to four album covers, or the one
    /// there is), translucent.
    fn ghost_mosaic(&mut self, p: &egui::Painter, rect: Rect, albums: &[usize], pal: &Palette) {
        let tint = Color32::WHITE.gamma_multiply(GHOST_ALPHA);
        let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let shown: Vec<usize> = albums.iter().take(4).copied().filter(|a| *a < self.lib.albums.len()).collect();
        let part = |this: &mut Player, r: Rect, radius: CornerRadius, album: Option<usize>| {
            let tex = album.and_then(|a| this.covers.get(&this.lib.albums[a].key, &this.lib.album_paths[a]));
            match tex {
                Some(t) => {
                    p.add(egui::epaint::RectShape::filled(r, radius, tint).with_texture(t.id(), uv));
                }
                None => {
                    p.rect_filled(r, radius, pal.placeholder.gamma_multiply(GHOST_ALPHA));
                }
            }
        };
        if shown.len() <= 1 {
            part(self, rect, CornerRadius::same(8), shown.first().copied());
            return;
        }
        let half = rect.width() / 2.0;
        for q in 0..4 {
            let r = Rect::from_min_size(rect.min + vec2((q % 2) as f32 * half, (q / 2) as f32 * half), vec2(half, half));
            let radius = CornerRadius {
                nw: if q == 0 { 8 } else { 0 },
                ne: if q == 1 { 8 } else { 0 },
                sw: if q == 2 { 8 } else { 0 },
                se: if q == 3 { 8 } else { 0 },
            };
            part(self, r, radius, Some(shown[q % shown.len()]));
        }
    }
}

#[cfg(test)]
mod tests {
    //! The Genres page in the egui player, headlessly in a 1024 x 768 window, as
    //! `tests/test_library_25.py` checks it in the Tk one: a click still opens a genre,
    //! a press becomes a drag after 5 pixels (the ghost under the pointer, the target
    //! marked), a drop beside the cards and Esc change nothing, the wheel and the
    //! edges scroll the grid during a drag, a drop opens the Merge dialog with the
    //! target's name filled in and the files' genre tags change, and several selected
    //! genres are dragged together.
    use super::*;
    use crate::player::Page;
    use egui::{Event, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, TouchPhase};
    use realhires::settings::Settings;
    use realhires::{i18n, musiclib, playerstate};
    use std::process::Command;
    use std::time::{Duration, Instant};

    const W: f32 = 1024.0;
    const H: f32 = 768.0;
    /// the genres, and how many songs each has
    const GENRES: [(&str, usize); 12] = [
        ("Ambient", 1),
        ("Blues", 1),
        ("Classical", 1),
        ("Disco", 1),
        ("Electronic", 1),
        ("Folk", 3),
        ("Funk", 1),
        ("Jazz", 2),
        ("Metal", 1),
        ("Pop", 1),
        ("Rock", 1),
        ("Soul", 1),
    ];

    fn song(dir: &std::path::Path, genre: &str, n: usize) -> String {
        let d = dir.join(format!("{genre} Album"));
        std::fs::create_dir_all(&d).unwrap();
        let out = d.join(format!("{n:02} {genre} {n}.flac")).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=44100:duration=1", 300 + 40 * n);
        let meta = [
            format!("title={genre} {n}"),
            format!("artist={genre} Band"),
            format!("album={genre} Album"),
            format!("track={n}"),
            format!("genre={genre}"),
        ];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        realhires::paths::abspath(&out)
    }

    fn genre_of(path: &str) -> String {
        let tags = realhires::probe::probe(path).unwrap().tags;
        tags.iter().find(|(k, _)| k == "genre").map(|(_, v)| v.clone()).unwrap_or_default()
    }

    fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
        let output = ctx.run_ui(raw, |ui| p.ui(ui));
        let mut out = vec![];
        output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    /// The alpha of what a frame painted exactly over `rect` (the ghost's picture), if anything.
    fn alpha_over(ctx: &egui::Context, p: &mut Player, rect: Rect) -> Option<u8> {
        fn walk(shape: &egui::Shape, rect: Rect, out: &mut Option<u8>) {
            match shape {
                egui::Shape::Rect(r) if r.rect.center().distance(rect.center()) < 1.0 && (r.rect.width() - rect.width()).abs() < 1.0 && r.fill.a() > 0 => {
                    *out = Some(r.fill.a());
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, rect, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), ..Default::default() };
        let output = ctx.run_ui(raw, |ui| p.ui(ui));
        let mut out = None;
        output.shapes.iter().for_each(|s| walk(&s.shape, rect, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// Frames until the grid stands still (it scrolls on for a few frames after a wheel
    /// step), then every text of the last one.
    fn still(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
        let mut last = vec![];
        for _ in 0..200 {
            let t = run(ctx, p, vec![]);
            let now: Vec<Rect> = p.genre_drag.cards.iter().map(|c| c.1).collect();
            if now == last && !now.is_empty() {
                return t;
            }
            last = now;
        }
        panic!("the grid never stood still");
    }

    fn wheel(dy: f32) -> Event {
        Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: TouchPhase::Move, source: MouseWheelSource::Wheel, modifiers: egui::Modifiers::NONE }
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        run(ctx, p, vec![Event::PointerMoved(at)]);
        run(ctx, p, vec![button(at, true)]);
        run(ctx, p, vec![button(at, false)]);
        run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
    }

    /// A click with Ctrl (Cmd on macOS) held: selects a genre card without select mode.
    fn command_click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        let m = egui::Modifiers::COMMAND;
        run(ctx, p, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let e = Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: m };
            run(ctx, p, vec![Event::ModifiersChanged(m), e]);
        }
        run(ctx, p, vec![Event::ModifiersChanged(egui::Modifiers::NONE), Event::PointerMoved(pos2(5.0, H - 5.0))]);
    }

    /// The middle of the part of a genre card's cover the grid shows, as drawn last (a
    /// card scrolled half under the page's title takes clicks only below it).
    fn card(p: &Player, name: &str) -> Pos2 {
        let c = p.genre_drag.cards.iter().find(|c| c.0 == name).unwrap_or_else(|| panic!("no card of {name} on the screen"));
        let shown = Rect::from_min_size(c.1.min, vec2(c.1.width(), c.1.width())).intersect(p.genre_drag.view);
        assert!(shown.height() > 30.0, "the card of {name} is out of sight: {:?} in {:?}", c.1, p.genre_drag.view);
        shown.center()
    }

    /// Press on `from` and move the pointer to `to` in steps, the button held.
    fn drag(ctx: &egui::Context, p: &mut Player, from: Pos2, to: Pos2) {
        run(ctx, p, vec![Event::PointerMoved(from)]);
        run(ctx, p, vec![button(from, true)]);
        for k in 1..=6 {
            run(ctx, p, vec![Event::PointerMoved(from.lerp(to, k as f32 / 6.0))]);
        }
    }

    fn drop_at(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        run(ctx, p, vec![button(at, false)]);
        run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
        run(ctx, p, vec![]);
    }

    fn text_at(t: &[(String, Rect)], s: &str) -> Pos2 {
        t.iter().rev().find(|(x, _)| x == s).unwrap_or_else(|| panic!("{s:?} is not shown")).1.center()
    }

    /// Answer the Merge dialog with OK, then the confirmation with Change, and wait for the files.
    fn merge(ctx: &egui::Context, p: &mut Player, songs: usize) {
        let t = run(ctx, p, vec![]);
        click(ctx, p, text_at(&t, "OK"));
        assert!(p.name_dialog.is_none(), "the name was taken");
        let t = run(ctx, p, vec![]);
        let question = t.iter().find(|(s, _)| s.contains("becomes")).unwrap_or_else(|| panic!("no confirmation: {t:?}")).0.clone();
        let n = if songs == 1 { "1 song".to_string() } else { format!("{songs} songs") };
        assert!(question.contains(&n), "the confirmation says how many files change ({n}): {question}");
        click(ctx, p, text_at(&t, "Change"));
        run_until(ctx, p, "the genres merged", |p| p.tag_job.as_ref().is_some_and(|j| j.done()) && p.library_status().is_none());
        p.tag_job = None;
        still(ctx, p);
    }

    #[test]
    fn genres_are_dragged_onto_each_other_to_merge() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-genre-drag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let mut files: Vec<(String, String)> = vec![]; // (genre, path)
        for (genre, n) in GENRES {
            for i in 1..=n {
                files.push((genre.to_string(), song(&music, genre, i)));
            }
        }
        let total = files.len();
        let genres_now = |files: &[(String, String)]| -> Vec<String> { files.iter().map(|(_, f)| genre_of(f)).collect() };
        let before = genres_now(&files);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.theme = "Light".into();
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == total && p.library_status().is_none());

        // ---- the page's hint, and only genres can be dragged
        p.go(Page::Genres);
        let t = still(&ctx, &mut p);
        assert!(t.iter().any(|(s, _)| s == "Drag a genre onto another to merge them."), "{t:?}");
        let hint = t.iter().find(|(s, _)| s.starts_with("Drag a genre")).unwrap().1;
        assert!(hint.right() < W - 20.0 && hint.left() > 200.0, "the hint fits the page: {hint:?}");
        assert!(p.genre_drag.cards.len() >= 6, "the cards of the first rows");
        let view = p.genre_drag.view;
        assert!(view.height() > 300.0 && view.bottom() < H, "{view:?}");
        let cover = p.genre_drag.cards[0].2;
        assert_eq!(cover.width(), cover.height());

        // ---- a click (press and release in place) still opens the genre
        let at = card(&p, "Blues");
        click(&ctx, &mut p, at);
        assert_eq!(p.page, Page::Group("genres", "Blues".into()));
        p.go(Page::Genres);
        still(&ctx, &mut p);
        // so does a press that moves less than 5 pixels
        let a = card(&p, "Blues");
        run(&ctx, &mut p, vec![Event::PointerMoved(a)]);
        run(&ctx, &mut p, vec![button(a, true)]);
        run(&ctx, &mut p, vec![Event::PointerMoved(a + vec2(3.0, 2.0))]);
        assert!(!p.genre_drag.dragging() && p.genre_drag.ghost.is_none(), "a drag before 5 px");
        run(&ctx, &mut p, vec![button(a + vec2(3.0, 2.0), false)]);
        run(&ctx, &mut p, vec![]);
        assert_eq!(p.page, Page::Group("genres", "Blues".into()));
        p.go(Page::Genres);
        still(&ctx, &mut p);

        // ---- 5 pixels make it a drag: the cover follows the pointer; over itself nothing is marked
        let a = card(&p, "Blues");
        run(&ctx, &mut p, vec![Event::PointerMoved(a)]);
        run(&ctx, &mut p, vec![button(a, true)]);
        run(&ctx, &mut p, vec![Event::PointerMoved(a + vec2(6.0, 3.0))]);
        run(&ctx, &mut p, vec![]);
        assert_eq!(p.genre_drag.names, vec!["Blues".to_string()]);
        assert!(p.genre_drag.target.is_none());
        let (ghost, badge) = p.genre_drag.ghost.expect("the ghost");
        assert!(ghost.center().distance(a + vec2(6.0, 3.0)) < 1.0, "under the pointer: {ghost:?}");
        assert!((ghost.width() / cover.width() - 0.8).abs() < 0.01 && badge == 0);
        // "a slightly transparent copy of the card"
        let alpha = alpha_over(&ctx, &mut p, ghost).expect("the ghost's picture");
        assert!((150..=220).contains(&alpha), "the ghost is translucent: alpha {alpha}");
        // over another card: that card is marked (its cover 6 % larger)
        let b = card(&p, "Ambient");
        for k in 1..=5 {
            run(&ctx, &mut p, vec![Event::PointerMoved((a + vec2(6.0, 3.0)).lerp(b, k as f32 / 5.0))]);
        }
        run(&ctx, &mut p, vec![]);
        assert_eq!(p.genre_drag.target.as_deref(), Some("Ambient"));
        let shown = p.genre_drag.cards.iter().find(|c| c.0 == "Ambient").unwrap().2;
        assert!((shown.width() / cover.width() - 1.06).abs() < 0.005, "{shown:?} {cover:?}");
        let plain = p.genre_drag.cards.iter().find(|c| c.0 == "Classical").unwrap().2;
        assert!((plain.width() - cover.width()).abs() < 0.01, "{plain:?} {cover:?}"); // (float rounding only)
        // dropped beside the cards (under the page's title): nothing happens
        let beside = pos2(view.center().x, view.top() - 30.0);
        run(&ctx, &mut p, vec![Event::PointerMoved(beside)]);
        run(&ctx, &mut p, vec![]);
        assert!(p.genre_drag.dragging() && p.genre_drag.target.is_none());
        drop_at(&ctx, &mut p, beside);
        assert!(!p.genre_drag.dragging() && p.genre_drag.ghost.is_none());
        assert!(p.name_dialog.is_none() && p.confirm.is_none() && p.tag_job.is_none() && p.page == Page::Genres);

        // ---- Esc during a drag ends it (the selection stays); letting go over a card does nothing
        let (a, b) = (card(&p, "Blues"), card(&p, "Ambient"));
        p.group_selected = vec!["Disco".into()];
        drag(&ctx, &mut p, a, b);
        assert!(p.genre_drag.dragging() && p.genre_drag.target.as_deref() == Some("Ambient"));
        run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        run(&ctx, &mut p, vec![]);
        assert!(!p.genre_drag.dragging() && p.genre_drag.ghost.is_none());
        assert_eq!(p.group_selected, vec!["Disco".to_string()], "Esc ended the drag only");
        run(&ctx, &mut p, vec![Event::PointerMoved(b + vec2(4.0, 4.0))]);
        assert!(!p.genre_drag.dragging(), "no new drag before the button is let go");
        drop_at(&ctx, &mut p, b + vec2(4.0, 4.0));
        assert!(p.name_dialog.is_none() && p.page == Page::Genres);
        // (Esc without a drag still clears the selection, as Done)
        run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        assert!(p.group_selected.is_empty());
        still(&ctx, &mut p);

        // ---- the wheel scrolls the grid during a drag, and the ghost stays under the pointer
        let a = card(&p, "Blues");
        let mid = view.center();
        drag(&ctx, &mut p, a, mid);
        let top0 = p.genre_drag.cards[0].1.top();
        run(
            &ctx,
            &mut p,
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: vec2(0.0, -150.0),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        still(&ctx, &mut p);
        assert!(p.genre_drag.dragging());
        let first = p.genre_drag.cards[0].clone();
        assert!(first.0 != "Ambient" || first.1.top() < top0 - 50.0, "the wheel scrolled the grid: {first:?} from {top0}");
        assert!(p.genre_drag.ghost.unwrap().0.center().distance(mid) < 1.0);
        // near the bottom edge the grid scrolls along, to its end
        let edge = pos2(mid.x, view.bottom() - 12.0);
        run(&ctx, &mut p, vec![Event::PointerMoved(edge)]);
        let t0 = Instant::now();
        while !p.genre_drag.cards.iter().any(|c| c.0 == "Soul" && c.1.bottom() <= view.bottom() + 1.0) {
            assert!(t0.elapsed() < Duration::from_secs(60), "the grid did not scroll along near its bottom edge");
            run(&ctx, &mut p, vec![]);
        }
        assert!(!p.genre_drag.cards.iter().any(|c| c.0 == "Ambient"), "the first row is out of sight");
        // near the top edge back to its start
        let edge = pos2(mid.x, view.top() + 12.0);
        run(&ctx, &mut p, vec![Event::PointerMoved(edge)]);
        let t0 = Instant::now();
        while !p.genre_drag.cards.iter().any(|c| c.0 == "Ambient" && c.1.top() >= view.top() - 1.0) {
            assert!(t0.elapsed() < Duration::from_secs(60), "the grid did not scroll back near its top edge");
            run(&ctx, &mut p, vec![]);
        }
        // away from the edges it stands still
        run(&ctx, &mut p, vec![Event::PointerMoved(beside)]);
        still(&ctx, &mut p);
        drop_at(&ctx, &mut p, beside);
        assert!(p.name_dialog.is_none() && p.tag_job.is_none());
        assert_eq!(genres_now(&files), before, "nothing was changed so far");

        // ---- Folk (3 songs) dropped onto Jazz (2 songs): the Merge dialog with both chosen, the
        // biggest first as always, and the target's name filled in
        let t0 = Instant::now();
        while !["Folk", "Jazz"].iter().all(|g| p.genre_drag.cards.iter().any(|c| c.0 == *g && view.contains(pos2(c.1.center().x, c.1.top() + c.1.width() / 2.0)))) {
            assert!(t0.elapsed() < Duration::from_secs(60), "Folk and Jazz are not both on the screen");
            let at = view.center();
            run(
                &ctx,
                &mut p,
                vec![
                    Event::PointerMoved(at),
                    Event::MouseWheel {
                        unit: MouseWheelUnit::Point,
                        delta: vec2(0.0, -40.0),
                        phase: TouchPhase::Move,
                        source: MouseWheelSource::Wheel,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            still(&ctx, &mut p);
        }
        let (a, b) = (card(&p, "Folk"), card(&p, "Jazz"));
        drag(&ctx, &mut p, a, b);
        run(&ctx, &mut p, vec![]);
        assert_eq!((p.genre_drag.names.clone(), p.genre_drag.target.clone()), (vec!["Folk".to_string()], Some("Jazz".to_string())));
        drop_at(&ctx, &mut p, b);
        assert!(!p.genre_drag.dragging() && p.page == Page::Genres, "the drop is no click");
        {
            let d = p.name_dialog.as_ref().expect("the Merge dialog");
            assert_eq!(d.title, "Merge 2 genres");
            assert_eq!((d.choices.clone(), d.text.as_str()), (vec!["Folk".to_string(), "Jazz".to_string()], "Jazz"));
        }
        merge(&ctx, &mut p, 3);
        for (g, f) in &files {
            let want = if g == "Folk" { "Jazz" } else { g.as_str() };
            assert_eq!(genre_of(f), want, "{f}");
        }
        assert_eq!(p.lib.genres.len(), 11);

        // ---- several selected genres (Ctrl-click; Cmd-click on macOS) are dragged together
        p.go(Page::Library);
        p.go(Page::Genres);
        still(&ctx, &mut p);
        // (the grid is where it was left: the wheel takes it back to its first row)
        let t0 = Instant::now();
        while !p.genre_drag.cards.iter().any(|c| c.0 == "Ambient" && c.1.top() >= p.genre_drag.view.top() - 1.0) {
            assert!(t0.elapsed() < Duration::from_secs(60), "the grid did not scroll back to its first row");
            run(&ctx, &mut p, vec![Event::PointerMoved(view.center()), wheel(120.0)]);
            still(&ctx, &mut p);
        }
        let at = card(&p, "Ambient");
        command_click(&ctx, &mut p, at);
        let at = card(&p, "Blues");
        command_click(&ctx, &mut p, at);
        assert_eq!(p.group_selected, vec!["Ambient".to_string(), "Blues".to_string()]);
        let t = still(&ctx, &mut p);
        // the lines under the title wrap before "2 selected" and the buttons (2.5: at 1024 px
        // the 2.3 line ran into them)
        let count = t.iter().find(|(s, _)| s == "2 selected").expect("N selected").1;
        let sub = t.iter().find(|(s, _)| s.contains("merge or rename")).expect("the line under the title").1;
        assert!(sub.right() <= count.left(), "{sub:?} runs into {count:?}");
        let (a, b) = (card(&p, "Blues"), card(&p, "Classical"));
        drag(&ctx, &mut p, a, b);
        run(&ctx, &mut p, vec![]);
        assert_eq!(p.genre_drag.names, vec!["Ambient".to_string(), "Blues".to_string()]);
        assert_eq!(p.genre_drag.target.as_deref(), Some("Classical"));
        assert_eq!(p.genre_drag.ghost.unwrap().1, 2, "the badge says how many");
        // a selected card is no target for the others
        let other = card(&p, "Ambient");
        run(&ctx, &mut p, vec![Event::PointerMoved(other)]);
        run(&ctx, &mut p, vec![]);
        assert!(p.genre_drag.target.is_none());
        run(&ctx, &mut p, vec![Event::PointerMoved(b)]);
        run(&ctx, &mut p, vec![]);
        drop_at(&ctx, &mut p, b);
        {
            let d = p.name_dialog.as_ref().expect("the Merge dialog");
            assert_eq!((d.title.as_str(), d.text.as_str()), ("Merge 3 genres", "Classical"));
            assert_eq!(d.choices.len(), 3);
        }
        merge(&ctx, &mut p, 2);
        for (g, f) in &files {
            let want = match g.as_str() {
                "Folk" => "Jazz",
                "Ambient" | "Blues" => "Classical",
                g => g,
            };
            assert_eq!(genre_of(f), want, "{f}");
        }
        assert!(p.group_selected.is_empty() && !p.group_select_mode, "done with the selection");
        assert_eq!(p.lib.genres.len(), 9);

        // ---- in select mode a click selects (no drag), and the other grouping pages have no drag
        p.group_select_mode = true;
        still(&ctx, &mut p);
        let at = card(&p, "Disco");
        click(&ctx, &mut p, at);
        assert_eq!((p.page.clone(), p.group_selected.clone()), (Page::Genres, vec!["Disco".to_string()]));
        p.done_selecting();
        p.go(Page::Years);
        for _ in 0..4 {
            run(&ctx, &mut p, vec![]);
        }
        let t = run(&ctx, &mut p, vec![]);
        assert!(!t.iter().any(|(s, _)| s.starts_with("Drag a genre")));

        // ---- Japanese
        i18n::set_thread_language("ja");
        p.go(Page::Genres);
        let t = still(&ctx, &mut p);
        let hint = i18n::tr("Drag a genre onto another to merge them.");
        assert!(hint != "Drag a genre onto another to merge them." && t.iter().any(|(s, _)| s == hint), "{hint}: {t:?}");
        i18n::set_thread_language("en");

        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
