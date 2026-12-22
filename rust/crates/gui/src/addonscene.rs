//! The scene an add-on shows when an album is clicked (the user's ask of 2026-12-22: a record
//! that comes out of its jacket and plays on a turntable; Rust desktop app).  The core's
//! `addonscene.rs` reads the scene; the Vinyl player (in the add-ons' own repository) is the add-on it was made for.
//!
//! * A click on an album's card (`Player::open_album_card()`; the covers of the Mainstream
//!   layout's rail too) opens the album's page as always and, when an add-on that shows scenes
//!   runs, asks it for one (`Addons::album()`).  Links to an album (a song's album name, Go to
//!   Album, Back) open the page alone.
//! * The scene stands where the page would (`Player::scene_ui()`, called by `album_page()`), so the
//!   sidebar and the playback bar stay in reach; **Show album** and Esc show the page, and
//!   leaving the page ends the scene.  An add-on that does not answer within `WAIT` is not waited for.
//! * At the scene's `play_at` the album starts in its order, as the page's Play button starts it;
//!   a song of the album that plays already goes on.  A group with a `spin` turns while a song of
//!   the album plays, one with a `needle` follows the album's position.
//!
//! With `$REALHIRES_NO_ANIMATION` set, and in the tests, the scene is at its end at once.

use std::collections::HashSet;
use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

use egui::epaint::{Vertex, WHITE_UV};
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Shape, Stroke, Ui, Vec2};
use realhires::addons as a;
use realhires::addonscene::{Item, Paint, Pose, Scene, Shape as S};
use realhires::i18n::tr_name;
use realhires::json::Value;
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{Page, Player};

/// How long the album's page waits for the add-on's answer before it is shown.
const WAIT: Duration = Duration::from_millis(if cfg!(test) { 20_000 } else { 400 });
/// How fast a spin reaches its speed and a needle its place (per second).
const SPIN_EASE: f32 = 4.0;
const NEEDLE_EASE: f32 = 5.5;

/// The scene shown.
pub struct Shown {
    pub key: String,
    pub scene: Scene,
    /// the scene's second
    pub t: f32,
    last: Instant,
    /// whether `play_at` has come
    pub started: bool,
    songs: HashSet<String>,
    /// for each group: its spin's angle (radians) and speed (radians a second), its needle's angle
    pub turns: Vec<(f32, f32, f32)>,
}

pub struct SceneUi {
    /// false: every scene is at its end at once
    pub animate: bool,
    /// the click whose answer is awaited: its number, the album and when it was
    asked: Option<(u64, String, Instant)>,
    clicks: u64,
    pub shown: Option<Shown>,
    /// where Show album was drawn (tests)
    pub songs_button: Option<Rect>,
}

impl Default for SceneUi {
    fn default() -> Self {
        SceneUi { animate: crate::phoneanim::on(), asked: None, clicks: 0, shown: None, songs_button: None }
    }
}

impl Shown {
    fn new(key: String, scene: Scene, songs: HashSet<String>) -> Shown {
        let turns = scene.groups.iter().map(|g| (0.0, 0.0, g.at(0.0).rotate)).collect();
        Shown { key, scene, t: 0.0, last: Instant::now(), started: false, songs, turns }
    }
}

impl SceneUi {
    /// Whether an add-on's answer is awaited (tests).
    #[cfg(test)]
    pub fn waits(&self) -> bool {
        self.asked.is_some()
    }

    #[cfg(test)]
    pub fn show_for_test(&mut self, key: String, scene: Scene, songs: Vec<String>) {
        self.shown = Some(Shown::new(key, scene, songs.into_iter().collect()));
    }

    /// Shows the album's page again; whether a scene was shown.
    pub fn close(&mut self) -> bool {
        self.asked = None;
        self.shown.take().is_some()
    }

    fn is_for(&self, key: &str) -> bool {
        self.shown.as_ref().is_some_and(|s| s.key == key) || self.asked.as_ref().is_some_and(|a| a.1 == key)
    }
}

/// `now` moved towards `to`.
fn near(now: f32, to: f32, rate: f32, dt: f32) -> f32 {
    now + (to - now) * (1.0 - (-rate * dt).exp())
}

impl Player {
    /// An album's card was clicked: its page, and an add-on's scene over it when one shows them.
    pub(crate) fn open_album_card(&mut self, key: &str) {
        self.go(Page::Album(key.to_string()));
        self.scene.close();
        let Some(&i) = self.lib.album_index.get(key) else { return };
        if crate::phone::is_phone(&self.ctx) {
            return;
        }
        let album = &self.lib.albums[i];
        self.scene.clicks += 1;
        let songs: Vec<Value> = album.tracks.iter().map(a::song_json).collect();
        if self.addons.list.album(self.scene.clicks, tr_name(&album.title), tr_name(&album.artist), songs) {
            self.scene.asked = Some((self.scene.clicks, key.to_string(), Instant::now()));
        }
    }

    /// The add-on's answer to the click with this number.
    pub(crate) fn scene_answer(&mut self, click: u64, scene: Option<Scene>) {
        let Some((_, key, _)) = self.scene.asked.take_if(|a| a.0 == click) else { return };
        let (Some(scene), Some(&i)) = (scene, self.lib.album_index.get(&key)) else { return };
        let songs = self.lib.albums[i].tracks.iter().map(|t| t.path.clone()).collect();
        self.scene.shown = Some(Shown::new(key, scene, songs));
    }

    /// Every frame: another page than the album's ends its scene.
    pub(crate) fn scene_tick(&mut self) {
        let here = matches!(&self.page, Page::Album(key) if self.scene.is_for(key));
        if !here || crate::phone::is_phone(&self.ctx) {
            self.scene.close();
        }
        self.scene.songs_button = None;
    }

    /// How far the album is, 0 to 1 (None: none of its songs is the one playing or paused).
    fn album_progress(&self, i: usize) -> Option<f32> {
        let now = self.now.as_ref().filter(|n| n.active)?;
        let tracks = &self.lib.albums[i].tracks;
        let at = tracks.iter().position(|t| t.path == now.path)?;
        let total: f64 = tracks.iter().map(|t| t.duration.max(0.0)).sum();
        let before: f64 = tracks[..at].iter().map(|t| t.duration.max(0.0)).sum();
        let position = self.engine.position().unwrap_or(0.0).clamp(0.0, tracks[at].duration.max(0.0));
        Some(if total > 0.0 { ((before + position) / total) as f32 } else { 0.0 })
    }

    /// The scene in the place of the album's page; false when the page is to be shown.
    pub(crate) fn scene_ui(&mut self, ui: &mut Ui, pal: &Palette, key: &str, i: usize) -> bool {
        if let Some((_, _, since)) = self.scene.asked.as_ref().filter(|a| a.1 == key) {
            // (nothing for a moment, so the page does not flash up before the scene)
            if since.elapsed() < WAIT {
                self.ctx.request_repaint_after(Duration::from_millis(15));
                return true;
            }
            self.scene.asked = None;
        }
        let Some(mut shown) = self.scene.shown.take().filter(|s| s.key == key) else { return false };

        // the way back and the way to the songs, above it
        let (mut back, mut songs) = (false, false);
        ui.horizontal(|ui| {
            back = !self.back.is_empty() && crate::library_pages::back_link(ui, pal, tr!("Back")).clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = crate::pages::pill_button(ui, pal, Some(Icon::ListView), tr!("Show album"), false, true);
                self.scene.songs_button = Some(r.rect);
                songs = r.clicked();
            });
        });
        if back {
            self.go_back();
            return true;
        }
        if songs {
            self.ctx.request_repaint();
            return true; // (the page from the next frame on)
        }

        let animate = self.scene.animate;
        let dt = shown.last.elapsed().as_secs_f32().min(0.1);
        shown.last = Instant::now();
        let end = shown.scene.end();
        shown.t = if animate { shown.t + dt } else { end };
        if !shown.started && shown.t >= shown.scene.play_at.unwrap_or(end) {
            shown.started = true;
            if shown.scene.play_at.is_some() {
                self.scene_plays(i, &shown.songs);
            }
        }
        let progress = self.album_progress(i);
        let playing = progress.is_some() && self.is_playing();
        let mut moving = shown.t < end;
        for (g, turn) in shown.scene.groups.iter().zip(shown.turns.iter_mut()) {
            if let Some(spin) = g.spin.filter(|_| animate) {
                let on = shown.t >= spin.from && (!shown.started || playing);
                turn.1 = near(turn.1, if on { spin.rpm * TAU / 60.0 } else { 0.0 }, SPIN_EASE, dt);
                turn.0 = (turn.0 + turn.1 * dt) % TAU;
                moving |= turn.1.abs() > 0.01;
            }
            let rest = g.at(shown.t).rotate;
            let to = match g.needle.filter(|n| shown.t >= n.at) {
                Some(n) if !shown.started => n.from,
                Some(n) => progress.map_or(rest, |p| n.from + (n.to - n.from) * p),
                None => rest,
            };
            turn.2 = if animate && g.needle.is_some() { near(turn.2, to, NEEDLE_EASE, dt) } else { to };
            moving |= (turn.2 - to).abs() > 0.05;
        }

        let room = ui.available_rect_before_wrap();
        self.paint_scene(ui, pal, &shown, room, i);
        ui.allocate_rect(room, egui::Sense::hover());
        if moving {
            self.ctx.request_repaint();
        }
        self.scene.shown = Some(shown);
        true
    }

    /// The needle is down: the album plays from its first song, unless one of its songs is
    /// playing (it goes on) or paused (it goes on from there).
    fn scene_plays(&mut self, i: usize, songs: &HashSet<String>) {
        if self.now.as_ref().is_some_and(|n| n.active && songs.contains(&n.path)) {
            if !self.is_playing() {
                self.toggle_play();
            }
            return;
        }
        let album = &self.lib.albums[i];
        let (paths, title) = (album.tracks.iter().map(|t| t.path.clone()).collect(), album.title.clone());
        self.play_in_order(paths, &title);
    }

    fn paint_scene(&mut self, ui: &Ui, pal: &Palette, shown: &Shown, room: Rect, i: usize) {
        let cover = self.covers.get_large(&shown.key, &self.lib.album_paths[i]);
        let scene = &shown.scene;
        let fit = (room.width() / scene.width).min(room.height() / scene.height).max(0.01);
        let origin = room.center() - vec2(scene.width, scene.height) * fit / 2.0;
        let painter = ui.painter_at(room);
        for (g, turn) in scene.groups.iter().zip(&shown.turns) {
            let pose = Pose { rotate: turn.2, ..g.at(shown.t) };
            if pose.alpha <= 0.0 || pose.scale <= 0.0 {
                continue;
            }
            let at = origin + vec2(pose.x, pose.y) * fit;
            let turned = pose.rotate.to_radians();
            for item in &g.items {
                let angle = if item.still { turned } else { turned + turn.0 };
                let place = Place { origin: at, scale: fit * pose.scale, angle, shift: vec2(item.x, item.y) };
                paint_item(ui, &painter, pal, item, &place, pose.alpha, cover.as_ref().map(|t| t.id()));
            }
        }
    }
}

/// Where a shape's own coordinates stand in the window.
struct Place {
    origin: Pos2,
    scale: f32,
    angle: f32,
    shift: Vec2,
}

impl Place {
    fn at(&self, p: Vec2) -> Pos2 {
        self.origin + self.turn(p + self.shift) * self.scale
    }

    fn turn(&self, v: Vec2) -> Vec2 {
        let (sin, cos) = self.angle.sin_cos();
        vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
    }
}

fn colour(paint: Paint, pal: &Palette, alpha: f32) -> Color32 {
    let c = match paint {
        Paint::Text => pal.text,
        Paint::Secondary => pal.secondary,
        Paint::Accent => pal.accent,
        Paint::Background => pal.bg,
        Paint::Rgba([r, g, b, a]) => Color32::from_rgba_unmultiplied(r, g, b, a),
    };
    c.gamma_multiply(alpha)
}

fn between(a: Color32, b: Color32, k: f32) -> Color32 {
    a.lerp_to_gamma(b, k.clamp(0.0, 1.0))
}

/// The outline of a rectangle with round corners around (0, 0), clockwise: each point and the
/// direction out of the shape there.
fn rect_outline(w: f32, h: f32, corner: f32, steps: usize) -> Vec<(Vec2, Vec2)> {
    let r = corner.min(w / 2.0).min(h / 2.0);
    let mut out = vec![];
    for (quarter, (sx, sy)) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
        let centre = vec2(sx * (w / 2.0 - r), sy * (h / 2.0 - r));
        for k in 0..=steps {
            let a = PI + (quarter as f32 + k as f32 / steps as f32) * PI / 2.0;
            let n = Vec2::angled(a);
            out.push((centre + n * r, n));
        }
    }
    out
}

fn circle_outline(r: f32, pixels: f32) -> Vec<(Vec2, Vec2)> {
    let n = (pixels.max(1.0).sqrt() * 9.0).clamp(24.0, 200.0) as usize;
    (0..n).map(|k| Vec2::angled(k as f32 / n as f32 * TAU)).map(|n| (n * r, n)).collect()
}

/// A filled convex shape with a soft edge `edge` points wide, also when it is turned or carries
/// a picture (egui smooths neither); `look` gives a point's colour and place in the picture.
fn fill(p: &egui::Painter, place: &Place, outline: &[(Vec2, Vec2)], edge: f32, tex: Option<egui::TextureId>, look: impl Fn(Vec2) -> (Color32, Pos2)) {
    let mut mesh = tex.map_or_else(egui::Mesh::default, egui::Mesh::with_texture);
    let n = outline.len() as u32;
    let half = edge / 2.0 / place.scale.max(1e-4);
    let (color, uv) = look(Vec2::ZERO);
    mesh.vertices.push(Vertex { pos: place.at(Vec2::ZERO), uv, color });
    for (q, dir) in outline {
        let (color, uv) = look(*q);
        mesh.vertices.push(Vertex { pos: place.at(*q - *dir * half), uv, color });
        mesh.vertices.push(Vertex { pos: place.at(*q + *dir * half), uv, color: Color32::TRANSPARENT });
    }
    for k in 0..n {
        let (a, b) = (1 + 2 * k, 1 + 2 * ((k + 1) % n));
        mesh.indices.extend([0, a, b, a, a + 1, b, b, a + 1, b + 1]);
    }
    p.add(Shape::mesh(mesh));
}

#[allow(clippy::too_many_arguments)]
fn paint_item(ui: &Ui, p: &egui::Painter, pal: &Palette, item: &Item, place: &Place, alpha: f32, cover: Option<egui::TextureId>) {
    let k = place.scale;
    let centre = place.at(Vec2::ZERO);
    match &item.shape {
        S::Rect { w, h, corner, color, color2 } => {
            let (top, bottom) = (colour(*color, pal, alpha), colour(*color2, pal, alpha));
            let outline = rect_outline(*w, *h, *corner, 8);
            fill(p, place, &outline, 1.0, None, |q| (between(top, bottom, q.y / h.max(0.01) + 0.5), WHITE_UV));
        }
        S::Circle { r, color, color2 } => {
            let (middle, rim) = (colour(*color, pal, alpha), colour(*color2, pal, alpha));
            fill(p, place, &circle_outline(*r, r * k), 1.0, None, |q| (between(middle, rim, q.length() / r.max(0.01)), WHITE_UV));
        }
        S::Ring { r, width, color } => {
            p.circle_stroke(centre, r * k, Stroke::new(width * k, colour(*color, pal, alpha)));
        }
        S::Rings { r, inner, count, width, color } => {
            let stroke = Stroke::new(width * k, colour(*color, pal, alpha));
            for i in 0..*count {
                let at = if *count > 1 { i as f32 / (*count - 1) as f32 } else { 1.0 };
                p.circle_stroke(centre, (inner + (r - inner) * at) * k, stroke);
            }
        }
        S::Sheen { r, inner, angle, width, color } => {
            const STEPS: u32 = 24;
            let mut mesh = egui::Mesh::default();
            for side in [0.0, 180.0] {
                let first = mesh.vertices.len() as u32;
                for i in 0..=STEPS {
                    let f = i as f32 / STEPS as f32;
                    let dir = Vec2::angled((angle + side + (f - 0.5) * width).to_radians());
                    let color = colour(*color, pal, alpha * (f * PI).sin().powi(2));
                    for d in [*inner, *r] {
                        mesh.vertices.push(Vertex { pos: place.at(dir * d), uv: WHITE_UV, color });
                    }
                    if i < STEPS {
                        let a = first + 2 * i;
                        mesh.indices.extend([a, a + 1, a + 2, a + 1, a + 3, a + 2]);
                    }
                }
            }
            p.add(Shape::mesh(mesh));
        }
        S::Line { points, width, color } => {
            let points = points.iter().map(|q| place.at(vec2(q[0], q[1]))).collect();
            p.add(Shape::line(points, Stroke::new(width * k, colour(*color, pal, alpha))));
        }
        S::Cover { size, corner, round } => {
            let outline = if *round { circle_outline(size / 2.0, size * k / 2.0) } else { rect_outline(*size, *size, *corner, 6) };
            let color = if cover.is_some() { Color32::WHITE } else { pal.placeholder }.gamma_multiply(alpha);
            let uv = |q: Vec2| if cover.is_some() { pos2(q.x / size.max(0.01) + 0.5, q.y / size.max(0.01) + 0.5) } else { WHITE_UV };
            fill(p, place, &outline, 1.0, cover, |q| (color, uv(q)));
            if cover.is_none() {
                // (a missing cover's note; not on a record's label, where the spindle stands on it)
                let r = Rect::from_center_size(centre, Vec2::splat(size * k * 0.36));
                if !*round {
                    icons::paint(p, r, Icon::Note, pal.placeholder_icon.gamma_multiply(alpha));
                }
            }
        }
        S::Text { text, size, width, bold, color } => {
            let px = (size * k).max(11.0);
            let color = colour(*color, pal, alpha);
            let galley = crate::pages::elided(ui, text, if *bold { look::title(px) } else { look::text(px) }, color, width * k);
            let at = Align2::CENTER_CENTER.anchor_size(centre, galley.size()).min;
            p.galley(at, galley, color);
        }
        S::Shadow { w, h, round, blur, alpha: strength } => {
            // (rings of less and less shadow, from half the blur inside the edge to half outside)
            const RINGS: usize = 5;
            let outline = if *round { circle_outline(w / 2.0, w * k / 2.0) } else { rect_outline(*w, *h, (blur / 2.0).min(w.min(*h) / 2.0), 8) };
            let n = outline.len() as u32;
            let mut mesh = egui::Mesh::default();
            let black = |s: f32| Color32::from_black_alpha((255.0 * strength * alpha * s) as u8);
            mesh.vertices.push(Vertex { pos: centre, uv: WHITE_UV, color: black(1.0) });
            for ring in 0..=RINGS {
                let f = ring as f32 / RINGS as f32;
                let color = black(1.0 - f * f * (3.0 - 2.0 * f));
                for (q, dir) in &outline {
                    mesh.vertices.push(Vertex { pos: place.at(*q + *dir * *blur * (f - 0.5)), uv: WHITE_UV, color });
                }
            }
            for i in 0..n {
                let j = (i + 1) % n;
                mesh.indices.extend([0, 1 + i, 1 + j]);
                for ring in 0..RINGS as u32 {
                    let (a, b) = (1 + ring * n, 1 + (ring + 1) * n);
                    mesh.indices.extend([a + i, b + i, a + j, a + j, b + i, b + j]);
                }
            }
            p.add(Shape::mesh(mesh));
        }
    }
}
