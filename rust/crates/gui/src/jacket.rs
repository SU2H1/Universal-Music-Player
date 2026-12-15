//! Now Playing's cover as a record sleeve (2.5, `docs/player-spec.md`, "2.5", items 2
//! and 9), the counterpart of Python's `player_jacket.py`.
//!
//! The square of the cover shows the cover, or its back: the album's songs over the
//! cover mirrored and blurred (`covers::back_picture()`, made once per cover in a
//! thread), never larger than the square.  A swipe, the dots, a sideways scroll or the
//! arrow keys turn the jacket about its vertical axis (`realhires::jacket::turn_frame()`):
//! the face is painted as a textured mesh whose far edge is shorter, so the turn has its
//! perspective, and darkened while it is turned away.  A click on the cover opens the
//! album; a right click opens the cover's menu (Cover…, Change Cover…, Search Cover
//! Online ▸, Go to Album).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use egui::{pos2, vec2, Color32, CornerRadius, Pos2, Rect, Sense, Ui};
use realhires::i18n::tr_name;
use realhires::jacket::{self as core, TurnFrame};
use realhires::musiclib::Album;
use realhires::{covers, tr};

use crate::cover_cache::LARGE_PX;
use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::pages::elided;
use crate::player::{fmt_time, Page, Player};

/// A press that moves further is a drag, not a click.
const DRAG_START: f32 = 5.0;
/// The cover's rounded corners on Now Playing.
pub const RADIUS: u8 = 12;
/// Backs kept (each a 480 x 480 texture).
const MAX_KEPT: usize = 12;

struct Turn {
    /// the face it started from is the back (the songs)
    from_songs: bool,
    dir: i32,
    p: f64,
    /// an eased move: (from, to, since, milliseconds); None while the pointer drags it
    anim: Option<(f64, f64, Instant, i64)>,
    drag: bool,
}

struct Back {
    tex: egui::TextureHandle,
    /// the cover's texture it was made from (a changed cover gets a new back)
    source: egui::TextureId,
}

type Made = (String, egui::TextureId, Option<egui::ColorImage>);

/// What a frame of the jacket asks of the page.
#[derive(Debug, PartialEq)]
pub enum Action {
    Nothing,
    /// a click on the cover, or on the album's name on the back (2.6, 1b): the album's page
    OpenAlbum,
    /// a click on an artist's name on the back (2.6, 1b): that artist's page
    OpenArtist(String),
}

/// How far (in rows) the songs fade into the cover at the list's top and bottom edges while
/// there are songs scrolled past them (2.6, 1).
const EDGE_FADE_ROWS: f32 = 0.6;

/// The space between the album's name and its disc number on the back (2.6, 1an).
const DISC_GAP: f32 = 8.0;

pub struct Jacket {
    turn: Option<Turn>,
    /// since when the back's text is fading in
    fade: Option<Instant>,
    backs: HashMap<String, Back>,
    order: VecDeque<String>,
    pending: HashSet<String>,
    /// covers whose back could not be made (not asked for again): the album and the cover's texture
    failed: HashSet<(String, egui::TextureId)>,
    tx: Sender<Made>,
    rx: Receiver<Made>,
    /// a phone's finger held on the jacket this frame: it turns over once the jacket is painted
    held: bool,
    /// set by a phone's full-screen player for one call: the cover is painted across the
    /// screen behind the square (`phoneplayer::backdrop()`), so its face is not painted again
    /// (the square still takes the pointer; its back and its turns are painted as anywhere)
    pub seamless: bool,
    /// with `seamless`, the cover across the screen (`phoneplayer::seamless_rect()`), the place
    /// for the back's texts in it (below the header, inside the screen) and the player's colours
    /// (at the top, and at the screen's foot):
    /// the user's report on 1.0 of 2026-12-14 ("when you flip it the back shrinks and the
    /// original image (front) is still displayed"), so the turn and the back fill the cover's
    /// place and the front is no longer painted behind them
    pub seamless_at: Option<(Rect, Rect, Color32, Color32)>,
    /// APK 1.2: where the back's button that turns the jacket back to its cover was (a phone)
    pub flip: Option<Rect>,
    /// APK 1.2, set by a phone's full-screen player for one call: the square cover moved
    /// sideways by a finger (`Player::cover_slide()`), the cover coming in after it (the next
    /// song's when it moves left, the previous one's when it moves right) and where they show
    pub slide: Option<(f32, Option<egui::TextureHandle>, Rect)>,
    /// frames of turns painted (the tests count them)
    pub frames: usize,
    pub last_frame: Option<TurnFrame>,
    /// what the square holds this frame: "cover", "songs" or "turn"
    pub shows: &'static str,
    /// the bounds of everything painted for the square this frame (never outside it)
    pub painted: Option<Rect>,
    /// the back's thin scroll bar, when more songs than fit
    pub bar: Option<Rect>,
    /// how far the back's songs are scrolled, and how tall they are
    pub scroll: (f32, f32),
    /// the names on the back that are links (2.6, 1b): the album's, then each artist's
    pub links: Vec<(Rect, crate::pages::Link)>,
    /// the back's list of songs (2.6, 1: the tests look at what is painted over it)
    pub list: Option<Rect>,
    /// an album of several discs (2.6, 1an): the disc shown next to the album's name (a click
    /// opens the menu of its discs), and the discs
    pub disc: Option<(Rect, i64, Vec<i64>)>,
}

impl Default for Jacket {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Jacket {
            turn: None,
            fade: None,
            backs: HashMap::new(),
            order: VecDeque::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            tx,
            rx,
            held: false,
            seamless: false,
            seamless_at: None,
            flip: None,
            slide: None,
            frames: 0,
            last_frame: None,
            shows: "cover",
            painted: None,
            bar: None,
            scroll: (0.0, 0.0),
            links: vec![],
            list: None,
            disc: None,
        }
    }
}

impl Jacket {
    /// A turn (or the fade after it) is going on.
    pub fn turning(&self) -> bool {
        self.turn.is_some() || self.fade.is_some()
    }

    /// The jacket is in the middle of a turn (not only fading its songs in after one).
    pub fn in_turn(&self) -> bool {
        self.turn.is_some()
    }

    /// Tests: the jacket held still in the middle of a turn from the cover (`songs` false) or
    /// from its songs, at `p` (0 to 1), until a test takes it away.
    #[cfg(test)]
    pub(crate) fn hold_turn(&mut self, songs: bool, p: f64) {
        self.turn = Some(Turn { from_songs: songs, dir: -1, p, anim: None, drag: false });
    }

    /// Tests: the turn over, and the back's songs fading in for an hour (with the animations on),
    /// or (`false`) done.
    #[cfg(test)]
    pub(crate) fn hold_fade(&mut self, on: bool) {
        self.turn = None;
        self.fade = on.then(|| Instant::now() + std::time::Duration::from_secs(3600));
    }

    /// The back of this album's cover is made.
    pub fn ready(&self, key: &str) -> bool {
        self.backs.contains_key(key)
    }

    /// How far the turn going on has come (0..1), for the tests.
    pub fn progress(&self) -> Option<f64> {
        self.turn.as_ref().map(|t| t.p)
    }

    /// The back's picture of the album `key`, once it has been made.
    pub fn back_texture(&self, key: &str) -> Option<egui::TextureHandle> {
        self.backs.get(key).map(|b| b.tex.clone())
    }

    fn fade_alpha(&self) -> f32 {
        match self.fade {
            Some(t) if core::fade_ms() > 0 => (t.elapsed().as_secs_f32() * 1000.0 / core::fade_ms() as f32).min(1.0),
            _ => 1.0,
        }
    }
}

/// The back of a cover, from its picture in the covers folder: mirrored, blurred and
/// under the scrim (`covers::back_picture()`).
fn make_back(paths: &[String]) -> Option<egui::ColorImage> {
    let png = covers::cached_cover_png(paths, LARGE_PX)?;
    let img = image::load_from_memory(&png).ok()?.to_rgb8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let back = covers::back_picture(img.as_raw(), w, h, 0, covers::BACK_SCRIM);
    (back.len() == w * w * 3).then(|| egui::ColorImage::from_rgb([w, w], &back))
}

/// The points of a square with rounded corners, in the square's own measure (0..1),
/// clockwise from the top left.
fn outline(radius: f32) -> Vec<Pos2> {
    let r = radius.clamp(0.0, 0.5);
    let mut pts = vec![];
    // the centre of each corner's circle, and the angle its arc starts at (quarter turns)
    for (cx, cy, start) in [(r, r, 2), (1.0 - r, r, 3), (1.0 - r, 1.0 - r, 0), (r, 1.0 - r, 1)] {
        for k in 0..=6 {
            let a = (start as f32 + k as f32 / 6.0) * std::f32::consts::FRAC_PI_2;
            pts.push(pos2(cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    pts
}

/// The colour with `keep` of its light (0 = black), as opaque as it was.
pub fn darker(c: Color32, keep: f32) -> Color32 {
    let k = |v: u8| (v as f32 * keep.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgb(k(c.r()), k(c.g()), k(c.b()))
}

/// APK 1.2: the gap between the square cover and the one coming in after it while a finger
/// slides it on a phone (points).
pub const SLIDE_GAP: f32 = 24.0;

/// The back's own picture painted again over the top and bottom `fade` pixels of its list
/// (2.6, 1), opaque at the list's edge and clear `fade` pixels inside it, `top` and `bottom`
/// strong (0..1): the songs scrolled past an edge fade into the cover instead of being cut
/// there.  The picture is the same texture with the same mapping as the back's (`square`
/// is the back), so the fade has no edge of its own; without a picture it is the plain
/// colour `flat`.
#[allow(clippy::too_many_arguments)]
pub fn edge_fade(painter: &egui::Painter, square: Rect, list: Rect, tex: Option<egui::TextureId>, flat: Color32, fade: f32, top: f32, bottom: f32) {
    let fade = fade.min(list.height() / 2.0);
    if fade <= 0.0 {
        return;
    }
    let mut mesh = match tex {
        Some(id) => egui::Mesh::with_texture(id),
        None => egui::Mesh::default(),
    };
    let uv = |p: Pos2| match tex {
        Some(_) => pos2((p.x - square.left()) / square.width().max(1.0), (p.y - square.top()) / square.height().max(1.0)),
        None => egui::epaint::WHITE_UV,
    };
    let base = if tex.is_some() { Color32::WHITE } else { flat };
    // (edge y, inner y, strength)
    for (edge, inner, strength) in [(list.top(), list.top() + fade, top), (list.bottom(), list.bottom() - fade, bottom)] {
        if strength <= 0.0 {
            continue;
        }
        let i = mesh.vertices.len() as u32;
        let solid = base.gamma_multiply(strength);
        for (y, color) in [(edge, solid), (inner, Color32::TRANSPARENT)] {
            for x in [list.left(), list.right()] {
                let pos = pos2(x, y);
                mesh.vertices.push(egui::epaint::Vertex { pos, uv: uv(pos), color });
            }
        }
        mesh.indices.extend([i, i + 1, i + 2, i + 1, i + 3, i + 2]);
    }
    if !mesh.vertices.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// One face of the jacket in the middle of a turn: `frame.width` wide about the middle of
/// `rect`, its far edge `frame.far` of the height, darkened; a fan of triangles from the
/// middle to the rounded outline, textured (or of one colour).
pub fn turn_mesh(rect: Rect, frame: &TurnFrame, tex: Option<egui::TextureId>, flat: Color32) -> egui::Mesh {
    let keep = (1.0 - frame.dark).clamp(0.0, 1.0) as f32;
    let color = match tex {
        Some(_) => Color32::from_gray((keep * 255.0).round() as u8),
        None => darker(flat, keep),
    };
    let mut mesh = match tex {
        Some(id) => egui::Mesh::with_texture(id),
        None => egui::Mesh::default(),
    };
    let width = (frame.width as f32).max(2.0 / rect.width().max(1.0)); // edge-on: the sleeve's own thickness
    let place = |u: f32, v: f32| -> Pos2 {
        let away = if frame.far_right { u } else { 1.0 - u };
        let height = 1.0 - (1.0 - frame.far as f32) * away;
        pos2(rect.center().x + (u - 0.5) * rect.width() * width, rect.center().y + (v - 0.5) * rect.height() * height)
    };
    let uv = |u: f32, v: f32| if tex.is_some() { pos2(u, v) } else { egui::epaint::WHITE_UV };
    mesh.vertices.push(egui::epaint::Vertex { pos: place(0.5, 0.5), uv: uv(0.5, 0.5), color });
    let pts = outline(RADIUS as f32 / rect.width().max(1.0));
    for p in &pts {
        mesh.vertices.push(egui::epaint::Vertex { pos: place(p.x, p.y), uv: uv(p.x, p.y), color });
    }
    let n = pts.len() as u32;
    for k in 0..n {
        mesh.indices.extend([0, 1 + k, 1 + (k + 1) % n]);
    }
    mesh
}

impl Player {
    /// Turn Now Playing's jacket to the cover (false) or the album's songs (true): the
    /// dots, a sideways scroll, the keys.  `dir`: which way the pointer went (0: to the
    /// songs as a drag to the left).
    pub fn turn_jacket(&mut self, songs: bool, dir: i32) {
        if songs == self.np_songs {
            return;
        }
        let dir = if dir != 0 {
            dir
        } else if songs {
            -1
        } else {
            1
        };
        let ms = core::flip_ms();
        let old = self.jacket.turn.take();
        self.np_songs = songs;
        self.jacket.fade = None;
        if ms <= 0 || (self.page != Page::NowPlaying && self.full_screen.is_none()) || self.now.is_none() {
            return;
        }
        // turned back in the middle of a turn: from where it is
        let (p, dir) = match old {
            Some(t) if t.from_songs == songs => (1.0 - t.p, -t.dir), // it was on its way to the other face
            Some(t) => (t.p, t.dir),                                  // a drag, or a turn springing back
            None => (0.0, dir),
        };
        self.jacket.turn = Some(Turn { from_songs: !songs, dir, p, anim: Some((p, 1.0, Instant::now(), core::rest_ms(p, true, ms))), drag: false });
    }

    /// Take the backs the threads made, and ask for the one of this cover if it is missing.
    fn jacket_backs(&mut self, ctx: &egui::Context, key: &str, paths: &[String], tex: Option<&egui::TextureHandle>) {
        while let Ok((k, source, image)) = self.jacket.rx.try_recv() {
            self.jacket.pending.remove(&k);
            let Some(image) = image else {
                self.jacket.failed.insert((k, source)); // a plain back; never made again and again
                continue;
            };
            let tex = ctx.load_texture(format!("jacket back {k}"), image, egui::TextureOptions::LINEAR);
            self.jacket.order.retain(|o| *o != k);
            self.jacket.order.push_back(k.clone());
            self.jacket.backs.insert(k, Back { tex, source });
            while self.jacket.order.len() > MAX_KEPT {
                if let Some(old) = self.jacket.order.pop_front() {
                    self.jacket.backs.remove(&old);
                }
            }
        }
        let Some(tex) = tex else {
            self.jacket.backs.remove(key); // no cover (any more): a plain back
            return;
        };
        let fresh = self.jacket.backs.get(key).is_some_and(|b| b.source == tex.id()) || self.jacket.failed.contains(&(key.to_string(), tex.id()));
        if !fresh && !self.jacket.pending.contains(key) {
            self.jacket.pending.insert(key.to_string());
            let (tx, k, paths, source, ctx) = (self.jacket.tx.clone(), key.to_string(), paths.to_vec(), tex.id(), ctx.clone());
            let _ = std::thread::Builder::new().name("jacket-back".into()).spawn(move || {
                let _ = tx.send((k, source, make_back(&paths)));
                ctx.request_repaint();
            });
        }
    }

    /// The cover's face in `rect`, moved sideways with the cover coming in after it while a
    /// finger slides it on a phone (`Jacket::slide`, APK 1.2).
    fn paint_cover_sliding(&mut self, ui: &Ui, rect: Rect, tex: Option<&egui::TextureHandle>, title: &str) {
        match self.jacket.slide.take() {
            Some((dx, beside, clip)) if dx != 0.0 => {
                let p = crate::phone::painter_in(ui, clip);
                crate::player::cover(&p, rect.translate(vec2(dx, 0.0)), tex, title, RADIUS);
                let step = rect.width() + SLIDE_GAP;
                let away = if dx < 0.0 { step } else { -step };
                crate::player::cover(&p, rect.translate(vec2(dx + away, 0.0)), beside.as_ref(), "", RADIUS);
            }
            _ => crate::player::cover(ui.painter(), rect, tex, title, RADIUS),
        }
    }

    /// The square of Now Playing's cover (`rect`), in the block of `left`: the cover, its
    /// back or a frame of the turn, and what the pointer and the keys do to it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn np_jacket(&mut self, ui: &mut Ui, pal: &Palette, rect: Rect, left: Rect, tex: Option<&egui::TextureHandle>, path: &str, album: Option<&Album>, title: &str) -> Action {
        self.jacket.painted = None;
        self.jacket.bar = None;
        self.jacket.links.clear();
        self.jacket.list = None;
        self.jacket.disc = None;
        let Some(album) = album else {
            // a song without an album: the cover only
            self.jacket.turn = None;
            self.jacket.shows = "cover";
            if !self.jacket.seamless {
                self.paint_cover_sliding(ui, rect, tex, title);
            }
            self.jacket.painted = Some(rect);
            let resp = ui.interact(rect, ui.scope_id().with("np-cover"), Sense::click());
            let path2 = path.to_string();
            crate::popmenu::menu(&resp, true, |ui| self.cover_menu(ui, &path2, true));
            return Action::Nothing;
        };
        let paths: Vec<String> = album.tracks.iter().map(|t| t.path.clone()).collect();
        let ctx = ui.ctx().clone();
        self.jacket_backs(&ctx, &album.key, &paths, tex);

        // ---- the pointer: a sideways drag that started in the block turns the jacket with it
        let (origin, latest, down, hover, dx_scroll) =
            ui.input(|i| (i.pointer.press_origin(), i.pointer.latest_pos(), i.pointer.primary_down(), i.pointer.hover_pos(), i.smooth_scroll_delta.x));
        // 2.6 (1aj): the pointer over a window, menu or pop-up that lies above the jacket (or a
        // press that started on one) is not the jacket's: only where egui's top layer is the
        // page's own does it hover, drag, scroll or take ← / →
        let layer = ui.layer_id();
        let mine = |pos: Pos2| ctx.layer_id_at(pos).is_none_or(|l| l == layer);
        let hover = hover.filter(|h| mine(*h));
        let origin = origin.filter(|o| mine(*o));
        let over = hover.is_some_and(|h| rect.contains(h));
        let dragging = self.jacket.turn.as_ref().is_some_and(|t| t.drag);
        // on a phone's full-screen player a sideways swipe plays the next or the previous song
        // (`fullscreen.rs`), so there the finger turns the jacket only by holding it
        let swipes_skip = crate::phone::is_phone(&ctx) && self.full_screen.is_some();
        match (down, origin, latest) {
            (true, Some(o), Some(p)) if left.contains(o) && !swipes_skip => {
                let d = p - o;
                if !dragging && self.jacket.turn.is_none() && d.x.abs() > DRAG_START && d.x.abs() > d.y.abs() {
                    self.jacket.fade = None;
                    self.jacket.turn = Some(Turn { from_songs: self.np_songs, dir: 1, p: 0.0, anim: None, drag: true });
                }
                if let Some(t) = self.jacket.turn.as_mut().filter(|t| t.drag) {
                    t.dir = if d.x > 0.0 { 1 } else { -1 };
                    t.p = core::drag_progress(d.x as f64, rect.width() as f64);
                    self.np_swiped = core::drag_finishes(d.x as f64, rect.width() as f64); // (what letting go here would do)
                }
            }
            _ if dragging => {
                // let go: the turn finishes, or springs back
                let finish = self.np_swiped;
                self.np_swiped = false;
                let ms = core::flip_ms();
                if let Some(mut t) = self.jacket.turn.take() {
                    if finish {
                        self.np_songs = !t.from_songs;
                    }
                    if ms > 0 {
                        t.drag = false;
                        t.anim = Some((t.p, if finish { 1.0 } else { 0.0 }, Instant::now(), core::rest_ms(t.p, finish, ms)));
                        self.jacket.turn = Some(t);
                    }
                }
            }
            _ => {}
        }
        // a sideways scroll over the block: the content moving left shows the songs, to the right the cover
        if hover.is_some_and(|h| left.contains(h)) && dx_scroll != 0.0 && !swipes_skip {
            self.np_hscroll += dx_scroll;
            if self.np_hscroll.abs() > core::SCROLL_PX as f32 {
                let songs = self.np_hscroll < 0.0;
                self.turn_jacket(songs, if songs { -1 } else { 1 });
                self.np_hscroll = 0.0;
            }
        } else {
            self.np_hscroll = 0.0;
        }
        // ← / → while the pointer is over the jacket turn it (that way); 2.31 (item 32): taken
        // from the frame's keys, so that they do not also skip a song (`Player::arrow_keys()`)
        if over && !down && !ctx.egui_wants_keyboard_input() {
            let key = ui.input_mut(|i| {
                let plain = !i.modifiers.alt && !i.modifiers.ctrl && !i.modifiers.command;
                if !plain {
                    0
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                    -1
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                    1
                } else {
                    0
                }
            });
            if key != 0 {
                self.turn_jacket(!self.np_songs, key);
            }
        }

        // ---- the turn's own time
        if let Some(t) = self.jacket.turn.as_mut() {
            if let Some((p0, target, since, ms)) = t.anim {
                let elapsed = since.elapsed().as_secs_f64() * 1000.0;
                t.p = core::progress_at(p0, target, elapsed, ms as f64);
                if elapsed >= ms as f64 {
                    let ended_on_songs = if target >= 1.0 { !t.from_songs } else { t.from_songs };
                    self.jacket.turn = None;
                    if target >= 1.0 && ended_on_songs && core::fade_ms() > 0 {
                        self.jacket.fade = Some(Instant::now());
                    }
                }
            }
        }
        if self.jacket.fade.is_some() && self.jacket.fade_alpha() >= 1.0 {
            self.jacket.fade = None;
        }
        if self.jacket.turning() {
            ctx.request_repaint();
        }

        // ---- painting
        let back_tex = self.jacket.backs.get(&album.key).map(|b| b.tex.clone());
        let flat_back = darker(pal.placeholder, 1.0 - covers::BACK_SCRIM as f32);
        let mut action = Action::Nothing;
        if let Some(t) = &self.jacket.turn {
            let frame = core::turn_frame(t.p, t.dir);
            let songs_face = if frame.other { !t.from_songs } else { t.from_songs };
            // (on a phone's seamless cover the turn fills the cover's place across the screen,
            // fading into the player's colour at its foot as the cover does)
            let across = self.jacket.seamless.then_some(self.jacket.seamless_at).flatten();
            let place = across.map_or(rect, |(r, _, _, _)| r);
            let mesh = if songs_face {
                turn_mesh(place, &frame, back_tex.as_ref().map(|b| b.id()), flat_back)
            } else {
                turn_mesh(place, &frame, tex.map(|x| x.id()), pal.placeholder)
            };
            self.jacket.painted = Some(Rect::from_points(&mesh.vertices.iter().map(|v| v.pos).collect::<Vec<_>>()));
            match across {
                Some((r, _, tint, _)) => {
                    let p = crate::phone::painter_in(ui, ui.ctx().viewport_rect());
                    p.add(egui::Shape::mesh(mesh));
                    crate::phoneplayer::cover_fade(&p, r, tint);
                }
                None => {
                    ui.painter().add(egui::Shape::mesh(mesh));
                }
            }
            self.jacket.frames += 1;
            self.jacket.last_frame = Some(frame);
            self.jacket.shows = "turn";
            // (the square still takes the pointer, so nothing under it is clicked through the turn)
            ui.interact(rect, ui.scope_id().with("np-cover"), Sense::click());
        } else if self.np_songs {
            self.jacket.shows = "songs";
            self.jacket.painted = Some(rect);
            // (on a phone's seamless cover the back's picture is painted across the screen
            // instead of the front, `fullscreen.rs`, and its texts fill the cover's place)
            let across = self.jacket.seamless.then_some(self.jacket.seamless_at).flatten();
            match &back_tex {
                _ if across.is_some() => {}
                Some(b) => {
                    let shape = egui::epaint::RectShape::filled(rect, CornerRadius::same(RADIUS), Color32::WHITE)
                        .with_texture(b.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
                    ui.painter().add(shape);
                }
                None => {
                    ui.painter().rect_filled(rect, CornerRadius::same(RADIUS), flat_back);
                }
            }
            let resp = ui.interact(rect, ui.scope_id().with("np-cover"), Sense::click());
            self.jacket_hold(&resp, path);
            let texts = across.map_or(rect, |(_, t, _, _)| t);
            match self.jacket_back(ui, texts, path, album, back_tex.as_ref().map(|b| b.id()), flat_back) {
                Some(crate::pages::Link::Album) => action = Action::OpenAlbum,
                Some(crate::pages::Link::Artist(name)) => action = Action::OpenArtist(name),
                None => {}
            }
        } else {
            self.jacket.shows = "cover";
            self.jacket.painted = Some(rect);
            if !self.jacket.seamless {
                self.paint_cover_sliding(ui, rect, tex, title);
            }
            let resp = ui.interact(rect, ui.scope_id().with("np-cover"), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                action = Action::OpenAlbum; // a click without a drag (a drag is not a click)
            }
            self.jacket_hold(&resp, path);
        }
        // issue #13 item 9 (the user's ask of 2026-12-13): on a phone, holding the jacket
        // turns it over to the album's songs, and holding its back turns it back
        if std::mem::take(&mut self.jacket.held) && self.jacket.turn.is_none() {
            self.turn_jacket(!self.np_songs, 0);
        }
        action
    }

    /// The back of the jacket: the album's title and artist, then its songs (number,
    /// title, time), inside the square `rect`, in white over the blurred cover (`back`, the
    /// picture's texture, else the plain colour `flat`).  The album's name and each artist's
    /// name are links (2.6, 1b); the link clicked is returned.
    ///
    /// 2.6 (1): nothing but the picture and the texts is drawn over the back.  egui's
    /// scroll area painted its own edge fades in the page's background colour (a hard grey
    /// line under the album's title with a lighter band below it, and the same at the
    /// bottom), so they are off here, and the songs fade into the picture itself instead
    /// (`edge_fade()`); the row under the pointer shows its number and time in white like
    /// its title instead of a lighter rounded box.
    fn jacket_back(&mut self, ui: &mut Ui, rect: Rect, path: &str, album: &Album, back: Option<egui::TextureId>, flat: Color32) -> Option<crate::pages::Link> {
        let l = core::back_layout(rect.width().round() as i64);
        let (pad, o) = (l.pad as f32, rect.min);
        let a = self.jacket.fade_alpha();
        let white = Color32::WHITE.gamma_multiply(a);
        let grey = Color32::WHITE.gamma_multiply(a * core::SECONDARY as f32);
        let painter = ui.painter_at(rect);
        let room = rect.width() - 2.0 * pad;
        // 2.6 (1an): an album of several discs shows one disc at a time, at first the disc of
        // the song playing; its number sits next to the album's name and opens the menu of the
        // discs (a song without a disc number counts as disc 1; the songs are in disc order)
        let mut discs: Vec<i64> = vec![];
        for t in &album.tracks {
            let d = t.disc.max(1);
            if !discs.contains(&d) {
                discs.push(d);
            }
        }
        let disc = if discs.len() > 1 {
            let first = album.tracks.iter().find(|t| t.path == path).map_or(discs[0], |t| t.disc.max(1));
            match &self.np_disc {
                Some((key, playing, chosen)) if *key == album.key && *playing == first && discs.contains(chosen) => *chosen,
                _ => {
                    self.np_disc = Some((album.key.clone(), first, first));
                    first
                }
            }
        } else {
            0
        };
        let disc_label = (disc > 0).then(|| ui.painter().layout_no_wrap(tr!("Disc {n}", n = disc), look::text(l.small_px as f32), grey));
        let disc_room = disc_label.as_ref().map_or(0.0, |g| g.size().x + DISC_GAP);
        // APK 1.2 (the user's ask of 2026-12-14: "add reverse button so user can go back to
        // jacket being displayed"): on a phone a button at the top right turns the jacket back
        // to its cover (holding it does too)
        let flip = crate::phone::is_phone(ui.ctx())
            .then(|| Rect::from_center_size(pos2(rect.right() - pad - 18.0, o.y + (l.title_y + l.artist_y) as f32 / 2.0), vec2(40.0, 40.0)));
        let room = room - flip.map_or(0.0, |_| 48.0);
        // the album's name and its artists, each a link (several artists: each its own)
        let title = elided(ui, tr_name(&album.title), look::title(l.title_px as f32), white, room - disc_room);
        let title_end = o.x + pad + title.size().x;
        let names = {
            let v = realhires::musiclib::split_artists(&album.artist, &self.lib.known);
            if v.is_empty() {
                vec![album.artist.clone()]
            } else {
                v
            }
        };
        let artists = crate::pages::artist_pieces(ui, look::text(l.small_px as f32), grey, &names, room);
        let mut clicked = None;
        for (line, pieces, color) in [(l.title_y, vec![(title, Some(crate::pages::Link::Album))], white), (l.artist_y, artists, grey)] {
            let mut x = o.x + pad;
            for (k, (g, link)) in pieces.into_iter().enumerate() {
                let r = Rect::from_min_size(pos2(x, o.y + line as f32 - g.size().y / 2.0), g.size());
                x += g.size().x;
                painter.galley(r.min, g, color);
                let Some(link) = link else { continue };
                let resp = ui.interact(r, ui.scope_id().with(("np-back-link", line, k)), Sense::click());
                if resp.hovered() && a >= 1.0 {
                    crate::pages::link_hover(ui, &painter, r, color);
                }
                if resp.clicked() {
                    clicked = Some(link.clone());
                }
                // (a right click on a name opens the cover's menu, as anywhere else on the back;
                // on a phone, holding it turns the jacket back)
                self.jacket_hold(&resp, path);
                self.jacket.links.push((r, link));
            }
        }
        self.jacket.flip = flip;
        if let Some(at) = flip {
            let resp = ui.interact(at, ui.scope_id().with("np-back-flip"), Sense::click());
            let shade = if resp.is_pointer_button_down_on() { 0.3 } else { 0.18 };
            painter.circle_filled(at.center(), 18.0, Color32::BLACK.gamma_multiply(shade * a));
            icons::paint(&painter, Rect::from_center_size(at.center(), vec2(24.0, 24.0)), Icon::Flip, white);
            if resp.clicked() {
                self.turn_jacket(false, 0);
            }
        }
        if let Some(g) = disc_label {
            let r = Rect::from_min_size(pos2(title_end + DISC_GAP, o.y + l.title_y as f32 - g.size().y / 2.0), g.size());
            painter.galley(r.min, g, grey);
            let resp = ui.interact(r, ui.scope_id().with("np-back-disc"), Sense::click());
            if resp.hovered() && a >= 1.0 {
                crate::pages::link_hover(ui, &painter, r, grey);
            }
            let mut chosen = None;
            crate::popmenu::menu(&resp, false, |ui| {
                for d in &discs {
                    let label = tr!("Disc {n}", n = d);
                    let tapped = if crate::phone::is_phone(ui.ctx()) {
                        crate::popmenu::choice(ui, Icon::Albums, &label, *d == disc, true)
                    } else {
                        ui.selectable_label(*d == disc, label).clicked()
                    };
                    if tapped {
                        chosen = Some(*d);
                    }
                }
            });
            if let (Some(d), Some(state)) = (chosen, self.np_disc.as_mut()) {
                state.2 = d;
            }
            self.jacket.disc = Some((r, disc, discs.clone()));
        }
        let inset = (pad / 2.0).max(3.0);
        // (on a phone's seamless cover the texts' place is no square: the songs go down to its
        // foot, above the song's title, APK 1.2)
        let across = self.jacket.seamless.then_some(self.jacket.seamless_at).flatten();
        let rows_h = match across {
            Some(_) => (rect.bottom() - inset - (o.y + l.list_top as f32)).max(l.row_h as f32),
            None => (l.rows * l.row_h) as f32,
        };
        let list = Rect::from_min_size(pos2(o.x + inset, o.y + l.list_top as f32), vec2(rect.width() - 2.0 * inset, rows_h));
        self.jacket.list = Some(list);
        let new_album = self.np_songs_album != album.key;
        self.np_songs_album = album.key.clone();
        let (text_font, bold_font) = (look::text(l.text_px as f32), look::title(l.text_px as f32));
        let mut play = None;
        let out = ui
            .scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
                ui.set_clip_rect(list.intersect(ui.clip_rect()));
                // (egui's own fades are in the page's colour, not the picture's: off)
                ui.spacing_mut().scroll.fade.strength = 0.0;
                egui::ScrollArea::vertical()
                    .id_salt(("np-jacket-songs", &album.key, disc))
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for t in album.tracks.iter().filter(|t| disc == 0 || t.disc.max(1) == disc) {
                            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), l.row_h as f32), Sense::click());
                            let playing = t.path == path;
                            if playing && new_album {
                                resp.scroll_to_me(None);
                            }
                            if !ui.is_rect_visible(r) {
                                continue;
                            }
                            let p = ui.painter();
                            // 2.6 (1): the row under the pointer has its number and time in white,
                            // like its title (no box, whose edges stood out against the cover)
                            let second = if resp.hovered() && a >= 1.0 { white } else { grey };
                            let mid = r.center().y;
                            let num_right = o.x + l.num_right as f32;
                            if playing {
                                let s = l.text_px as f32 + 2.0;
                                icons::paint(p, Rect::from_center_size(pos2(num_right - s * 0.5, mid), vec2(s, s)), Icon::Speaker, white);
                            } else if t.track > 0 {
                                p.text(pos2(num_right, mid), egui::Align2::RIGHT_CENTER, t.track.to_string(), text_font.clone(), second);
                            }
                            let when = if t.duration > 0.0 { fmt_time(t.duration) } else { String::new() };
                            let time = p.text(pos2(o.x + l.time_right as f32, mid), egui::Align2::RIGHT_CENTER, &when, text_font.clone(), second);
                            let x = o.x + l.title_x as f32;
                            let font = if playing { bold_font.clone() } else { text_font.clone() };
                            let name = elided(ui, &t.display_title(), font, white, time.left() - 10.0 - x);
                            p.galley(pos2(x, mid - name.size().y / 2.0), name, white);
                            // Android 1.3.1 (the user's report of 2026-12-15, "Responsiveness of
                            // pressing song behind song is slow"): on a phone one tap plays the
                            // song, as in the phone's other lists (it took a double tap, as a
                            // double click on the desktop, which the phone often missed)
                            let tapped = if crate::phone::is_phone(ui.ctx()) { resp.clicked() } else { resp.double_clicked() };
                            if tapped {
                                play = Some(t.path.clone());
                            }
                            self.jacket_hold(&resp, path);
                            self.np_hits.album_songs.push((r.intersect(list), t.path.clone(), playing));
                        }
                    })
            })
            .inner;
        // more songs than fit: a thin bar
        let (view, content, offset) = (list.height(), out.content_size.y, out.state.offset().y);
        self.jacket.scroll = (offset, content);
        // the songs scrolled under the album's title (or past the bottom) fade into the cover
        let fade = l.row_h as f32 * EDGE_FADE_ROWS;
        let below = (content - view - offset).max(0.0);
        let (top, bottom) = ((offset / fade).clamp(0.0, 1.0), (below / fade).clamp(0.0, 1.0));
        match across {
            // the picture lies across the screen (`place`): the songs fade into it at the top,
            // and into the player's colour at the foot, where the picture has faded into it
            Some((place, _, tint, foot)) => {
                edge_fade(&painter, place, list, back, flat, fade, top, 0.0);
                // (the colour `phoneplayer::backdrop()` paints at the list's foot)
                let screen = ui.ctx().viewport_rect();
                let from = place.bottom().min(screen.bottom());
                let t = ((list.bottom() - from) / (screen.bottom() - from).max(1.0)).clamp(0.0, 1.0);
                edge_fade(&painter, place, list, None, tint.lerp_to_gamma(foot, t), fade, 0.0, bottom);
            }
            None => edge_fade(&painter, rect, list, back, flat, fade, top, bottom),
        }
        if content > view + 0.5 {
            let length = (view * view / content).max(12.0).min(view);
            let off = (view - length) * (offset / (content - view)).clamp(0.0, 1.0);
            let bar = Rect::from_min_size(pos2(o.x + (l.bar_right - l.bar_w) as f32, list.top() + off), vec2(l.bar_w as f32, length));
            painter.rect_filled(bar, CornerRadius::same(1), grey);
            self.jacket.bar = Some(bar);
        }
        if let Some(p) = play {
            let paths: Vec<String> = album.tracks.iter().map(|t| t.path.clone()).collect();
            self.play_list(paths, Some(&p), &album.title);
        }
        clicked
    }

    /// Search Cover Online ▸ (2.5): MusicBrainz… (the cover search window) and Google
    /// Images (the browser), for the album of this song.
    pub(crate) fn search_cover_menu(&mut self, ui: &mut Ui, path: &str) {
        // (on a phone in place under its row, APK 1.2)
        crate::popmenu::sub(ui, Icon::Search, tr!("Search Cover Online"), |ui| {
            if crate::popmenu::item(ui, Icon::Search, tr!("MusicBrainz…"), true) {
                self.open_cover_search(path);
                ui.close();
            }
            if crate::popmenu::item(ui, Icon::Network, tr!("Google Images"), true) {
                self.search_cover_google(path);
                ui.close();
            }
        });
    }

    /// Search Cover Online → Google Images: the browser looks for the cover of the song's album.
    pub fn search_cover_google(&mut self, path: &str) {
        let url = match self.lib.track(path) {
            Some(t) => covers::cover_search_url(&t.album_artist, &t.artist, &t.album, &t.display_title()),
            None => covers::cover_search_url("", "", "", &realhires::paths::stem(path)),
        };
        let _ = crate::web::open_url(&url);
    }

    /// Search Cover Online → MusicBrainz…: the Cover window of the song's album, and in it
    /// the search for covers on MusicBrainz.
    pub fn open_cover_search(&mut self, path: &str) {
        self.open_cover_window(path);
        if let Some(w) = self.cover_win.as_mut().filter(|w| w.path == path) {
            w.open_search();
        }
    }

    /// The right-click menu of a cover (2.5): Cover… (the Cover window), Change Cover…,
    /// Search Cover Online ▸ and, on Now Playing, Go to Album.
    pub(crate) fn cover_menu(&mut self, ui: &mut Ui, path: &str, go_album: bool) {
        // (on a phone the rows of its other menus, APK 1.2)
        use crate::popmenu::{item, sep};
        if self.connlib.is_connected() {
            // 2.16: another computer's library in use: its covers are changed there
            if let Some(key) = self.lib.album_of(path).map(|a| a.key.clone()).filter(|_| go_album) {
                if item(ui, Icon::Albums, tr!("Go to Album"), true) {
                    self.go(Page::Album(key));
                    ui.close();
                }
            }
            self.menu_elsewhere(ui);
            return;
        }
        if item(ui, Icon::Albums, tr!("Cover…"), true) {
            self.open_cover_window(path);
            ui.close();
        }
        if item(ui, Icon::Folder, tr!("Change Cover…"), true) {
            self.change_cover(path);
            ui.close();
        }
        self.search_cover_menu(ui, path);
        if go_album {
            if let Some(key) = self.lib.album_of(path).map(|a| a.key.clone()) {
                sep(ui);
                if item(ui, Icon::Albums, tr!("Go to Album"), true) {
                    self.go(Page::Album(key));
                    ui.close();
                }
            }
        }
    }

    /// What a right click (or a held finger) on the jacket does: the cover's menu (`cover_menu()`),
    /// or on a phone (issue #13 item 9: "Press holding the jacket is the content list",
    /// 2026-12-13) it turns the jacket over, once the jacket is painted; there the Cover window,
    /// Change Cover… and Search Cover Online are in the album page cover's menu, which a tap on
    /// the jacket opens.
    fn jacket_hold(&mut self, resp: &egui::Response, path: &str) {
        if crate::phone::is_phone(&resp.ctx) {
            // a held finger, or a right click where the phone layout has a mouse (as the other
            // holds of the phone layout)
            if resp.secondary_clicked() {
                self.jacket.held = true;
            }
        } else {
            resp.context_menu(|ui| self.cover_menu(ui, path, true));
        }
    }

    /// Change Cover… of a cover's own menu: the Cover window, and its file chooser at once.
    pub fn change_cover(&mut self, path: &str) {
        self.open_cover_window(path);
        if let Some(w) = self.cover_win.as_mut().filter(|w| w.path == path && !w.busy) {
            w.pick_now = true;
        }
    }
}

#[cfg(test)]
mod tests {
    //! The turning jacket and the cover search inside the whole player, headless, at
    //! 1024 x 768: the turn's geometry, the back inside the cover's square (mirrored and
    //! blurred, the album's songs, scrolling), the dots, a drag that follows the pointer
    //! and springs back or finishes, the keys, a click opening the album, the cover
    //! menus, and Search Cover Online → MusicBrainz… against a small MusicBrainz and
    //! Cover Art Archive on 127.0.0.1 (never the real ones).
    use super::*;
    use crate::player::Player;
    use realhires::settings::Settings;
    use realhires::{musiclib, playerstate};
    use std::io::{Read, Write};
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const SCREEN: egui::Vec2 = vec2(1024.0, 768.0);

    fn ffmpeg(args: &[&str]) {
        let st = Command::new(realhires::probe::tool("ffmpeg")).args(["-v", "error", "-y"]).args(args).status().unwrap();
        assert!(st.success(), "{args:?}");
    }

    fn song(dir: &std::path::Path, album: &str, title: &str, artist: &str, n: u32) -> String {
        let d = dir.join(album);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join(format!("{n:02} {title}.flac"));
        let src = format!("sine=frequency={}:sample_rate=8000:duration=6", 300 + 20 * n);
        let meta = [format!("title={title}"), format!("artist={artist}"), format!("album={album}"), format!("track={n}")];
        let mut args: Vec<&str> = vec!["-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        let out = f.to_string_lossy().into_owned();
        args.push(&out);
        ffmpeg(&args);
        out
    }

    fn frame(ctx: &egui::Context, p: &mut Player, events: Vec<egui::Event>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), SCREEN)), events, ..Default::default() };
        ctx.run_ui(input, |ui| p.ui(ui)).drop_without_applying_deltas();
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}");
            frame(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn button(at: Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() }
    }

    /// Move there, press, let go (each in its own frame), and move away.
    fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        frame(ctx, p, vec![egui::Event::PointerMoved(at)]);
        frame(ctx, p, vec![button(at, egui::PointerButton::Primary, true)]);
        frame(ctx, p, vec![button(at, egui::PointerButton::Primary, false)]);
        frame(ctx, p, vec![egui::Event::PointerMoved(pos2(5.0, 763.0))]);
    }

    fn click_stay(ctx: &egui::Context, p: &mut Player, at: Pos2, which: egui::PointerButton) {
        frame(ctx, p, vec![egui::Event::PointerMoved(at)]);
        frame(ctx, p, vec![button(at, which, true)]);
        frame(ctx, p, vec![button(at, which, false)]);
    }

    fn key(k: egui::Key) -> egui::Event {
        egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }
    }

    /// Every text the last of a few frames drew, where, and in what colour.
    fn texts(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect, Color32, egui::FontId)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect, Color32, egui::FontId)>) {
            match shape {
                egui::Shape::Text(t) => {
                    let s = t.galley.job.sections.first();
                    let color = if t.override_text_color.is_some() { t.override_text_color.unwrap() } else { s.map(|s| s.format.color).unwrap_or(t.fallback_color) };
                    let color = if color == Color32::PLACEHOLDER { t.fallback_color } else { color };
                    out.push((t.galley.text().to_string(), t.visual_bounding_rect(), color, s.map(|s| s.format.font_id.clone()).unwrap_or_default()));
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        for _ in 0..2 {
            frame(ctx, p, vec![]);
        }
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), SCREEN)), ..Default::default() };
        let output = ctx.run_ui(input, |ui| p.ui(ui));
        let mut out = vec![];
        output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    fn names(t: &[(String, Rect, Color32, egui::FontId)]) -> Vec<String> {
        t.iter().map(|x| x.0.clone()).collect()
    }

    fn new_texts(before: &[String], after: &[String]) -> Vec<String> {
        let mut rest: Vec<&String> = before.iter().collect();
        let mut out = vec![];
        for t in after {
            if t.starts_with("Analysing moods") || t.starts_with("ムードを解析中") {
                continue;
            }
            match rest.iter().position(|b| *b == t) {
                Some(i) => {
                    rest.remove(i);
                }
                None => out.push(t.clone()),
            }
        }
        out
    }

    fn at(t: &[(String, Rect, Color32, egui::FontId)], text: &str) -> Pos2 {
        t.iter().rev().find(|x| x.0 == text).unwrap_or_else(|| panic!("no {text:?} in {:?}", names(t))).1.center()
    }

    #[test]
    fn a_turn_stays_inside_the_square_and_has_its_perspective() {
        let rect = Rect::from_min_size(pos2(100.0, 50.0), vec2(320.0, 320.0));
        let mut widths = vec![];
        for dir in [-1, 1] {
            for k in 0..=40 {
                let p = k as f64 / 40.0;
                let f = core::turn_frame(p, dir);
                let mesh = turn_mesh(rect, &f, None, Color32::from_rgb(200, 100, 50));
                let b = Rect::from_points(&mesh.vertices.iter().map(|v| v.pos).collect::<Vec<_>>());
                assert!(rect.expand(0.01).contains_rect(b), "{p} {dir}: {b:?} leaves {rect:?}");
                assert!((b.center().x - rect.center().x).abs() < 0.01, "it turns about its middle");
                assert_eq!(mesh.indices.len() % 3, 0);
                assert!(mesh.indices.iter().all(|i| (*i as usize) < mesh.vertices.len()));
                // the far edge is the shorter one
                let tall = |x: f32| {
                    let ys: Vec<f32> = mesh.vertices.iter().filter(|v| (v.pos.x - x).abs() < b.width() * 0.02 + 0.3).map(|v| v.pos.y).collect();
                    ys.iter().cloned().fold(f32::MIN, f32::max) - ys.iter().cloned().fold(f32::MAX, f32::min)
                };
                if f.width > 0.3 && (0.05..0.95).contains(&p) {
                    let (left, right) = (tall(b.left()), tall(b.right()));
                    assert_eq!(right < left, f.far_right, "{p} {dir}: {left} {right}");
                }
                // darkened while it is turned away, never lighter than the colour
                let c = mesh.vertices[0].color;
                assert!(c.r() <= 200 && (p == 0.0 || p == 1.0 || c.r() < 200), "{p}: {c:?}");
                if dir == 1 {
                    widths.push(b.width());
                }
            }
        }
        assert!(widths[0] > 319.0 && widths[40] > 319.0 && widths[20] < 4.0, "full, edge-on, full: {widths:?}");
        assert!(widths[..20].windows(2).all(|w| w[1] <= w[0]) && widths[20..].windows(2).all(|w| w[1] >= w[0]));
        // a textured face keeps the picture's own corners at the outline (not mirrored again)
        let mesh = turn_mesh(rect, &core::turn_frame(0.0, 1), Some(egui::TextureId::Managed(7)), Color32::WHITE);
        assert!(mesh.vertices.iter().all(|v| (0.0..=1.0).contains(&v.uv.x) && (0.0..=1.0).contains(&v.uv.y)));
        let left = mesh.vertices.iter().min_by(|a, b| a.pos.x.total_cmp(&b.pos.x)).unwrap();
        assert!(left.uv.x < 0.01, "{left:?}");
        assert_eq!(mesh.vertices[0].color, Color32::WHITE);
    }

    /// A MusicBrainz and a Cover Art Archive in one small server: the search answers with
    /// three releases, two of which have a front cover.
    struct Fake {
        url: String,
        seen: Arc<Mutex<Vec<(String, String)>>>,
        most: Arc<AtomicUsize>,
        full: Vec<u8>,
    }

    fn picture(size: usize) -> Vec<u8> {
        let mut img = realhires::imaging::Rgb::new(size, size, 30);
        for y in 0..size {
            for x in 0..size {
                img.set(x, y, if x < size / 2 { [200, 40, 40] } else { [40, 60, 220] });
            }
        }
        realhires::imaging::to_png(&img)
    }

    fn fake_services() -> Fake {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let most = Arc::new(AtomicUsize::new(0));
        let active = Arc::new(AtomicUsize::new(0));
        let (thumb, full) = (picture(250), picture(600));
        let (seen2, most2, full2) = (seen.clone(), most.clone(), full.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (seen, most, active, thumb, full) = (seen2.clone(), most2.clone(), active.clone(), thumb.clone(), full2.clone());
                std::thread::spawn(move || {
                    let mut buf = [0u8; 8192];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buf[..n]).to_string();
                    let path = request.split_whitespace().nth(1).unwrap_or("").to_string();
                    let agent = request.lines().find(|l| l.to_lowercase().starts_with("user-agent:")).map(|l| l[11..].trim().to_string()).unwrap_or_default();
                    seen.lock().unwrap().push((path.clone(), agent));
                    let covers = path.starts_with("/release/") || path.starts_with("/img/");
                    if covers {
                        most.fetch_max(active.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    }
                    let ok = |ctype: &str, body: &[u8]| {
                        let mut out = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
                        out.extend_from_slice(body);
                        out
                    };
                    let parts: Vec<&str> = path.split('?').next().unwrap_or("").trim_matches('/').split('/').collect();
                    let answer = match parts.as_slice() {
                        ["ws", "2", "release"] => {
                            let rel = |id: &str, date: &str, country: &str, format: &str| {
                                format!(
                                    r#"{{"id":"{id}","title":"Night Drive","status":"Official","date":"{date}","country":"{country}","score":100,"track-count":14,"artist-credit":[{{"name":"The Example Band","joinphrase":"","artist":{{"id":"a1","name":"The Example Band"}}}}],"release-group":{{"id":"rg1","primary-type":"Album","secondary-types":[]}},"media":[{{"position":1,"format":"{format}","track-count":14}}]}}"#
                                )
                            };
                            let body = format!(
                                r#"{{"created":"2026-11-25T00:00:00Z","count":3,"offset":0,"releases":[{},{},{}]}}"#,
                                rel("rel-one", "2001-03-07", "JP", "CD"),
                                rel("rel-none", "2003", "", "Cassette"),
                                rel("rel-two", "2015-10-01", "XW", "CD")
                            );
                            ok("application/json", body.as_bytes())
                        }
                        ["release", id @ ("rel-one" | "rel-two"), kind @ ("front" | "front-250")] => {
                            format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: /img/{id}-{kind}.png\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
                        }
                        ["img", name] => {
                            std::thread::sleep(Duration::from_millis(60));
                            ok("image/png", if name.ends_with("-front-250.png") { &thumb } else { &full })
                        }
                        _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    };
                    if covers {
                        // (answered: the client may ask for the next one as soon as it has read this)
                        active.fetch_sub(1, Ordering::SeqCst);
                    }
                    let _ = stream.write_all(&answer);
                    let _ = stream.flush();
                });
            }
        });
        Fake { url, seen, most, full }
    }

    #[test]
    fn the_jacket_turns_over_and_covers_come_from_musicbrainz() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        realhires::i18n::set_thread_language("English");
        let tmp = std::env::temp_dir().join(format!("rhr-player-jacket-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music");
        let fake = fake_services();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(realhires::coverart::SERVER_ENV, &fake.url);
        std::env::set_var(realhires::musicbrainz::INTERVAL_ENV, "0");
        std::env::remove_var(core::NO_ANIMATION_ENV); // the turn takes its time here
        let songs: Vec<String> = (1..=14).map(|n| song(&music, "Night Drive", &format!("Song Number {n}"), "The Example Band", n)).collect();
        let plain = song(&music, "Plain", "No Cover Here", "Someone", 1);
        // plain lyrics, so Now Playing keeps its two halves (2.6, 1v: a song without lyrics
        // has the cover in the middle)
        for s in &songs {
            std::fs::write(realhires::lyrics::sidecar(s, ".txt"), "Words of the song\n").unwrap();
        }
        // the cover: yellow on the left, dark blue on the right
        let cover_file = music.join("Night Drive").join("cover.png");
        ffmpeg(&["-f", "lavfi", "-i", "color=c=0x101060:s=300x300:d=1,drawbox=x=0:y=0:w=150:h=300:color=0xf0d020:t=fill", "-frames:v", "1", &cover_file.to_string_lossy()]);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.musicbrainz_server = fake.url.clone();
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 15);
        let album = p.lib.albums.iter().find(|a| a.title == "Night Drive").cloned().unwrap();
        p.play_list(songs.clone(), Some(&songs[1]), "Night Drive");
        run_until(&ctx, &mut p, "playback", |p| p.engine.position().is_some());
        if p.is_playing() {
            p.toggle_play();
        }
        p.go(Page::NowPlaying);
        run_until(&ctx, &mut p, "the cover and its back", |p| p.jacket.ready(&album.key) && p.np_hits.cover.is_some());
        frame(&ctx, &mut p, vec![]);
        let cover = p.np_hits.cover.unwrap();
        assert!(cover.width() >= 120.0 && (cover.width() - cover.height()).abs() < 0.5, "{cover:?}");
        let side = p.layout_ui.sidebar_rect.expect("the sidebar").right(); // (2.5: the layout's width)
        assert!(cover.right() < side + (SCREEN.x - side) / 2.0 + 1.0, "in the left half at 1024 x 768: {cover:?}");
        assert_eq!((p.jacket.shows, p.jacket.painted), ("cover", Some(cover)));
        assert!(p.np_hits.album_songs.is_empty() && p.np_hits.dots.len() == 2);

        // ---- a dot turns the jacket: frames of the turn, each inside the square, then the back
        let frames = p.jacket.frames;
        let dot = p.np_hits.dots[1].center();
        click(&ctx, &mut p, dot);
        assert!(p.np_songs, "the songs are chosen at once; the turn shows it");
        let (mut seen, mut narrow) = (vec![], f64::MAX);
        let t0 = Instant::now();
        while p.jacket.turning() {
            assert!(t0.elapsed() < Duration::from_secs(60), "the turn never ended");
            frame(&ctx, &mut p, vec![]);
            if p.jacket.shows == "turn" {
                let b = p.jacket.painted.expect("a frame of the turn");
                assert!(cover.expand(0.5).contains_rect(b), "{b:?} leaves the cover's square {cover:?}");
                let f = p.jacket.last_frame.unwrap();
                seen.push(f.other);
                narrow = narrow.min(f.width);
                assert!(p.np_hits.album_songs.is_empty(), "the faces are pictures only during the turn");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(p.jacket.frames > frames, "no frame of the turn was drawn");
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "first the cover, then its back: {seen:?}");
        if seen.len() >= 6 {
            // (a machine that drew this many frames saw the jacket get narrow on the way; whether one of them
            // caught the back mid-turn depends on the runner's timing (macOS arm64 drew nine, all on the
            // front), so the side it ends on is checked by the state below instead)
            assert!(narrow < 0.9 && seen.contains(&false), "{narrow} {seen:?}");
        }
        frame(&ctx, &mut p, vec![]);
        assert_eq!((p.jacket.shows, p.jacket.painted), ("songs", Some(cover)));

        // ---- the back: inside the square, white on the blurred cover, the song playing bold
        let rows = p.np_hits.album_songs.clone();
        let layout = core::back_layout(cover.width().round() as i64);
        assert!(layout.rows < 14, "this album has more songs than fit ({} rows)", layout.rows);
        assert!(!rows.is_empty() && rows.len() as i64 <= layout.rows + 1, "{} rows", rows.len());
        assert!(rows.iter().all(|r| cover.contains_rect(r.0)), "a row leaves the square: {rows:?} in {cover:?}");
        assert_eq!(rows.iter().filter(|r| r.2).map(|r| r.1.clone()).collect::<Vec<_>>(), vec![songs[1].clone()]);
        let t = texts(&ctx, &mut p);
        let inside: Vec<_> = t.iter().filter(|x| cover.intersects(x.1)).cloned().collect();
        assert!(inside.iter().all(|x| cover.expand(1.0).contains_rect(x.1)), "a text leaves the square");
        let named = |s: &str| inside.iter().find(|x| x.0 == s).cloned().unwrap_or_else(|| panic!("{s:?} is not on the back: {:?}", names(&inside)));
        assert_eq!(named("Night Drive").2, Color32::WHITE);
        assert_eq!(named("Night Drive").3.family, look::title(13.0).family, "the album's title in bold");
        let artist = named("The Example Band");
        assert!(artist.2.a() < 255 && artist.2.a() > 120 && artist.1.top() > named("Night Drive").1.top(), "{artist:?}");
        assert_eq!(named("Song Number 2").3.family, look::title(13.0).family, "the song playing in bold");
        assert_eq!(named("Song Number 1").3.family, look::text(13.0).family);
        assert_eq!(named("Song Number 1").2, Color32::WHITE);
        assert!(inside.iter().any(|x| x.0 == "0:06" && x.2.a() < 255), "the times, in the secondary white");
        let bar = p.jacket.bar.expect("more songs than fit: a thin bar");
        assert!(cover.contains_rect(bar) && bar.width() <= 3.5 && bar.right() > cover.right() - 8.0, "{bar:?}");
        // its picture: the cover mirrored (yellow was on the left, so the back is light on the right)
        let back = super::make_back(&songs).expect("the back's picture");
        let px = |x: usize| back.pixels[back.size[0] * (back.size[1] / 2) + x];
        let (l, r) = (px(back.size[0] / 8), px(back.size[0] * 7 / 8));
        assert!(r.r() as i32 > l.r() as i32 + 40, "mirrored: {l:?} {r:?}");
        assert!(r.r() < 140, "under the scrim: {r:?}");
        let mid = px(back.size[0] / 2);
        assert!(mid.r() > l.r() + 15 && mid.r() + 15 < r.r(), "blurred across the middle: {l:?} {mid:?} {r:?}");

        // ---- the wheel scrolls the songs inside the square
        let over = pos2(cover.center().x, cover.top() + layout.list_top as f32 + layout.row_h as f32 * 1.5);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(over)]);
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -200.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        };
        frame(&ctx, &mut p, vec![wheel]);
        run_until(&ctx, &mut p, "the songs to scroll", |p| p.jacket.scroll.0 > 100.0);
        for _ in 0..40 {
            frame(&ctx, &mut p, vec![]); // (egui keeps scrolling for a few frames)
            std::thread::sleep(Duration::from_millis(5));
        }
        let rows = p.np_hits.album_songs.clone();
        assert!(rows.iter().all(|r| cover.contains_rect(r.0)) && rows.iter().all(|r| r.1 != songs[0]), "{rows:?}");
        assert!(p.jacket.bar.unwrap().top() > bar.top() + 1.0 && cover.contains_rect(p.jacket.bar.unwrap()));
        assert!(p.np_songs && p.page == Page::NowPlaying);
        // a double-click plays that song with the album as the list
        let row = rows.iter().find(|r| r.0.height() > layout.row_h as f32 - 1.0 && !r.2).cloned().expect("a whole row");
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(row.0.center())]);
        for pressed in [true, false, true, false] {
            frame(&ctx, &mut p, vec![button(row.0.center(), egui::PointerButton::Primary, pressed)]);
        }
        run_until(&ctx, &mut p, "the double-clicked song", |p| p.now.as_ref().is_some_and(|n| n.path == row.1));
        assert_eq!(p.queue_name, "Night Drive");
        if p.is_playing() {
            p.toggle_play();
        }
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(5.0, 763.0))]);
        for _ in 0..30 {
            frame(&ctx, &mut p, vec![]);
        }

        // ---- a drag turns the jacket with the pointer: let go early and it springs back
        let c = cover.center();
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(c)]);
        frame(&ctx, &mut p, vec![button(c, egui::PointerButton::Primary, true)]);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(c + vec2(30.0, 2.0))]);
        frame(&ctx, &mut p, vec![]);
        assert_eq!(p.jacket.shows, "turn");
        let got = p.jacket.progress().expect("the turn follows the pointer");
        assert!((got - 30.0 / cover.width() as f64).abs() < 0.01, "{got}");
        assert!(!p.jacket.last_frame.unwrap().far_right || p.jacket.last_frame.unwrap().far < 1.0);
        assert!(p.np_songs, "30 px is not a turn yet");
        frame(&ctx, &mut p, vec![button(c + vec2(30.0, 2.0), egui::PointerButton::Primary, false)]);
        run_until(&ctx, &mut p, "the jacket to spring back", |p| !p.jacket.turning());
        frame(&ctx, &mut p, vec![]);
        assert!(p.np_songs && p.jacket.shows == "songs", "let go at 30 px: it springs back");
        // half the cover's width is a quarter turn (edge-on); past it the other face shows
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(c)]);
        frame(&ctx, &mut p, vec![button(c, egui::PointerButton::Primary, true)]);
        let far = cover.width() * 0.7;
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(c + vec2(far * 0.5, 0.0))]);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(c + vec2(far, 3.0))]);
        frame(&ctx, &mut p, vec![]);
        let f = p.jacket.last_frame.unwrap();
        assert!((p.jacket.progress().unwrap() - 0.7).abs() < 0.01 && f.other, "{f:?}");
        assert!(cover.expand(0.5).contains_rect(p.jacket.painted.unwrap()));
        assert!(p.np_songs, "not before the pointer lets go");
        frame(&ctx, &mut p, vec![button(c + vec2(far, 3.0), egui::PointerButton::Primary, false)]);
        assert!(!p.np_songs, "let go past 60 px: the jacket turns over");
        run_until(&ctx, &mut p, "the turn to finish", |p| !p.jacket.turning());
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(5.0, 763.0))]);
        frame(&ctx, &mut p, vec![]);
        assert_eq!((p.jacket.shows, p.page.clone()), ("cover", Page::NowPlaying), "a drag is not a click");

        // ---- the keys turn it while the pointer is over it, and only then
        frame(&ctx, &mut p, vec![key(egui::Key::ArrowRight)]);
        assert!(!p.np_songs, "the pointer is elsewhere");
        // 2.31 (issue #13 item 32): there → plays the next song; the paused song is taken back
        assert!(p.now.as_ref().is_some_and(|n| n.path != row.1), "→ away from the jacket plays the next song");
        p.previous();
        run_until(&ctx, &mut p, "the song before", |p| p.now.as_ref().is_some_and(|n| n.path == row.1) && p.engine.position().is_some());
        if p.is_playing() {
            p.toggle_play();
        }
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(c)]);
        frame(&ctx, &mut p, vec![key(egui::Key::ArrowRight)]);
        assert!(p.np_songs);
        run_until(&ctx, &mut p, "the turn", |p| !p.jacket.turning());
        frame(&ctx, &mut p, vec![key(egui::Key::ArrowLeft)]);
        assert!(!p.np_songs);
        // turned again in the middle of the turn: it goes back from where it is
        frame(&ctx, &mut p, vec![key(egui::Key::ArrowLeft)]);
        assert!(p.np_songs && p.jacket.turning());
        run_until(&ctx, &mut p, "the turn", |p| !p.jacket.turning());
        frame(&ctx, &mut p, vec![key(egui::Key::ArrowRight)]);
        run_until(&ctx, &mut p, "the turn", |p| !p.jacket.turning());
        assert!(!p.np_songs);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(5.0, 763.0))]);
        for _ in 0..30 {
            frame(&ctx, &mut p, vec![]);
        }

        // ---- 2.6 (1aj): a window over the jacket takes the pointer, so nothing under it turns it
        p.open_info();
        for _ in 0..10 {
            frame(&ctx, &mut p, vec![]);
        }
        let win = ctx.memory(|m| m.area_rect(egui::Id::unique("player-playback-info"))).expect("the Playback info window");
        let under = if win.contains(c) { c } else { win.intersect(cover).center() };
        assert!(win.contains(under) && cover.contains(under), "the window lies over the jacket: {win:?} {cover:?}");
        let off = vec2(cover.width() * 0.7, 3.0);
        let to = if win.contains(under + off) { under + off } else { under - off };
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(under)]);
        frame(&ctx, &mut p, vec![key(egui::Key::ArrowRight)]);
        frame(&ctx, &mut p, vec![button(under, egui::PointerButton::Primary, true)]);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(under.lerp(to, 0.5))]);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(to)]);
        frame(&ctx, &mut p, vec![]);
        assert!(p.jacket.turn.is_none() && p.jacket.shows == "cover", "a drag on the window turned the jacket");
        frame(&ctx, &mut p, vec![button(to, egui::PointerButton::Primary, false)]);
        let sideways = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(-400.0, 0.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        };
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(under)]);
        for _ in 0..10 {
            frame(&ctx, &mut p, vec![sideways.clone()]);
        }
        for _ in 0..60 {
            frame(&ctx, &mut p, vec![]); // (egui spreads a scroll over a few frames)
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!p.np_songs && !p.jacket.turning() && p.jacket.shows == "cover", "the window's pointer turned the jacket");
        assert!(p.info.is_some() && p.page == Page::NowPlaying);
        // closed again, the same key turns it
        p.info = None;
        for _ in 0..5 {
            frame(&ctx, &mut p, vec![egui::Event::PointerMoved(c)]);
        }
        frame(&ctx, &mut p, vec![key(egui::Key::ArrowRight)]);
        assert!(p.np_songs);
        run_until(&ctx, &mut p, "the turn", |p| !p.jacket.turning());
        frame(&ctx, &mut p, vec![key(egui::Key::ArrowLeft)]);
        run_until(&ctx, &mut p, "the turn", |p| !p.jacket.turning());
        assert!(!p.np_songs);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(5.0, 763.0))]);
        for _ in 0..30 {
            frame(&ctx, &mut p, vec![]);
        }

        // ---- the cover's menu, and a click that opens the album
        let before = names(&texts(&ctx, &mut p));
        click_stay(&ctx, &mut p, c, egui::PointerButton::Secondary);
        let after = texts(&ctx, &mut p);
        assert_eq!(new_texts(&before, &names(&after)), ["Cover…", "Change Cover…", "Search Cover Online", "Go to Album"]);
        click_stay(&ctx, &mut p, at(&after, "Go to Album"), egui::PointerButton::Primary);
        frame(&ctx, &mut p, vec![]);
        assert_eq!(p.page, Page::Album(album.key.clone()));
        p.go(Page::NowPlaying);
        for _ in 0..30 {
            frame(&ctx, &mut p, vec![]);
        }
        click(&ctx, &mut p, c);
        assert_eq!(p.page, Page::Album(album.key.clone()), "a click on the cover opens the album");
        assert!(p.cover_win.is_none());
        // the album page's cover: the same menu without Go to Album, and a click opens the Cover window
        for _ in 0..30 {
            frame(&ctx, &mut p, vec![]);
        }
        let page_cover = p.album_cover_rect.expect("the album page's cover").center();
        click(&ctx, &mut p, page_cover);
        assert!(p.cover_win.as_ref().is_some_and(|w| w.target_paths().len() == 14), "a click opens the Cover window");
        assert_eq!(p.page, Page::Album(album.key.clone()));
        p.cover_win = None;
        for _ in 0..30 {
            frame(&ctx, &mut p, vec![]);
        }
        let before = names(&texts(&ctx, &mut p));
        click_stay(&ctx, &mut p, page_cover, egui::PointerButton::Secondary);
        let after = texts(&ctx, &mut p);
        assert_eq!(new_texts(&before, &names(&after)), ["Cover…", "Change Cover…", "Search Cover Online"]);
        click_stay(&ctx, &mut p, at(&after, "Cover…"), egui::PointerButton::Primary);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(5.0, 763.0))]);
        assert!(p.cover_win.is_some(), "Cover… opens the Cover window");

        // ---- Search Cover Online → MusicBrainz…: the releases' covers from the archive
        run_until(&ctx, &mut p, "the cover read", |p| p.cover_win.as_ref().is_some_and(|w| w.idle()));
        let shown = texts(&ctx, &mut p);
        click_stay(&ctx, &mut p, at(&shown, "Search Cover Online"), egui::PointerButton::Primary);
        let menu = texts(&ctx, &mut p);
        assert_eq!(new_texts(&names(&shown), &names(&menu)), ["MusicBrainz…", "Google Images"]);
        click_stay(&ctx, &mut p, at(&menu, "MusicBrainz…"), egui::PointerButton::Primary);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(5.0, 763.0))]);
        let search = |p: &Player| p.cover_win.as_ref().and_then(|w| w.search.as_ref()).map(|s| (s.done, s.tiles.len(), s.releases.len(), s.status_text()));
        assert!(search(&p).is_some(), "MusicBrainz… opens the cover search");
        {
            let s = p.cover_win.as_ref().unwrap().search.as_ref().unwrap();
            assert_eq!((s.album.as_str(), s.artist.as_str()), ("Night Drive", "The Example Band"));
        }
        run_until(&ctx, &mut p, "the covers", |p| search(p).is_some_and(|s| s.0));
        assert_eq!(search(&p).unwrap(), (true, 2, 3, "2 covers found. Click one to see it large.".to_string()));
        let t = texts(&ctx, &mut p);
        let s = p.cover_win.as_ref().unwrap().search.as_ref().unwrap();
        let (win, tiles) = (s.rect.expect("the window"), s.tile_rects.clone());
        assert!(Rect::from_min_size(pos2(0.0, 0.0), SCREEN).contains_rect(win), "the window fits 1024 x 768: {win:?}");
        assert!(tiles.len() == 2 && tiles.iter().all(|r| win.contains_rect(*r)), "{tiles:?} in {win:?}");
        for want in ["Night Drive", "The Example Band", "2001 · JP · CD", "2015 · XW · CD", "Use this cover", "Back to the covers"] {
            let there = t.iter().any(|x| x.0 == want && win.contains_rect(x.1));
            assert_eq!(there, !matches!(want, "Use this cover" | "Back to the covers"), "{want}");
        }
        assert!(t.iter().any(|x| x.0.starts_with("Covers come from the Cover Art Archive")), "the credit");
        // a click shows it large with its size; Use this cover sets it as Change cover… does
        click(&ctx, &mut p, tiles[0].center());
        run_until(&ctx, &mut p, "the chosen cover", |p| p.cover_win.as_ref().and_then(|w| w.search.as_ref()).is_some_and(|s| s.picture.is_some()));
        let t = texts(&ctx, &mut p);
        assert!(t.iter().any(|x| x.0.starts_with("600 × 600 pixels · PNG")), "{:?}", names(&t));
        assert!(t.iter().any(|x| x.0 == "Night Drive — The Example Band  ·  2001 · JP · CD"));
        assert!(t.iter().any(|x| x.0 == "All 14 songs of this album") && t.iter().any(|x| x.0 == "This song only"));
        let mtimes: Vec<i64> = songs.iter().map(|s| p.lib.track(s).map(|t| t.mtime_ns).unwrap_or(0)).collect();
        // 2.5: the song double-clicked above is loaded and paused, and its FFmpeg waits with the file
        // open; Windows refuses to replace it then ("Access is denied", song 7 on the Windows runner),
        // and on Linux the same refusal is made here while any process has the file open
        let root = std::fs::canonicalize(&music).unwrap().to_string_lossy().into_owned();
        let check = cfg!(target_os = "linux").then(|| {
            realhires::embed::add_in_use_check(std::sync::Arc::new(move |f: &str| {
                std::fs::canonicalize(f).is_ok_and(|c| c.to_string_lossy().starts_with(&root)) && crate::audio::tests::held_open(f)
            }))
        });
        let releases = p.engine.releases();
        click(&ctx, &mut p, at(&t, "Use this cover"));
        assert!(p.cover_win.as_ref().is_some_and(|w| w.search.is_none() && (w.busy || !w.summary.is_empty())), "the Cover window sets it");
        run_until(&ctx, &mut p, "the covers to be changed", |p| p.cover_win.as_ref().is_some_and(|w| w.idle() && !w.summary.is_empty()));
        // the summary first: a cover that could not be written says why here (the Windows runner
        // timed out below twice without saying more)
        assert_eq!(p.cover_win.as_ref().unwrap().summary, "Changed the cover of 14 songs.");
        if let Some(id) = check {
            realhires::embed::remove_in_use_check(id);
        }
        if cfg!(any(windows, target_os = "linux")) {
            assert!(p.engine.releases() > releases, "the engine let go of the loaded song for its new cover");
        }
        run_until(&ctx, &mut p, "the song taken up again", |p| !p.engine.retake_pending());
        assert!(!p.is_playing() && p.now.as_ref().is_some_and(|n| n.path == row.1), "still loaded and paused");
        let t0 = Instant::now();
        while !songs.iter().zip(&mtimes).all(|(s, m)| p.lib.track(s).is_some_and(|t| t.mtime_ns != *m)) {
            if t0.elapsed() > Duration::from_secs(90) {
                let disk: Vec<i64> = songs
                    .iter()
                    .map(|s| std::fs::metadata(s).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos() as i64).unwrap_or(-1))
                    .collect();
                let now: Vec<Option<i64>> = songs.iter().map(|s| p.lib.track(s).map(|t| t.mtime_ns)).collect();
                panic!(
                    "timed out waiting for the library reading the changed songs: before {mtimes:?}, in the library {now:?}, on disk {disk:?}, updating {}, again {}",
                    p.library_updating(),
                    p.lib_again
                );
            }
            frame(&ctx, &mut p, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(covers::cover_source(&[songs[3].clone()]).map(|s| (s.kind, s.data)), Some(("embedded", fake.full.clone())));
        // what was asked: the album's artist and title of MusicBrainz, the releases' ids of
        // the archive, each once, one download at a time, by name, and never a path
        let seen = fake.seen.lock().unwrap().clone();
        let paths: Vec<&str> = seen.iter().map(|s| s.0.as_str()).collect();
        assert_eq!(paths.len(), 8, "{paths:?}");
        assert!(paths[0].starts_with("/ws/2/release?query=release%3A%22Night+Drive%22+AND+artist%3A%22The+Example+Band%22&limit=12"), "{}", paths[0]);
        assert_eq!(
            paths[1..],
            ["/release/rel-one/front-250", "/img/rel-one-front-250.png", "/release/rel-none/front-250", "/release/rel-two/front-250", "/img/rel-two-front-250.png", "/release/rel-one/front", "/img/rel-one-front.png"]
        );
        assert!(seen.iter().all(|s| s.1 == realhires::musicbrainz::user_agent()), "{seen:?}");
        assert!(!seen.iter().any(|s| s.0.contains("Music") || s.0.contains("flac") || s.0.contains("Song")), "a path or a song was sent");
        assert_eq!(fake.most.load(Ordering::SeqCst), 1, "one download at a time");
        assert!(crate::web::fake::opened().is_empty(), "no browser");

        // ---- in Japanese; a song without a cover turns too (a plain sleeve)
        p.cover_win = None;
        realhires::i18n::set_thread_language("日本語");
        p.play_list(vec![plain.clone()], Some(&plain), "Plain");
        run_until(&ctx, &mut p, "playback", |p| p.now.as_ref().is_some_and(|n| n.path == plain) && p.engine.position().is_some());
        if p.is_playing() {
            p.toggle_play();
        }
        p.go(Page::NowPlaying);
        for _ in 0..30 {
            frame(&ctx, &mut p, vec![]);
        }
        let cover = p.np_hits.cover.unwrap();
        let before = names(&texts(&ctx, &mut p));
        click_stay(&ctx, &mut p, cover.center(), egui::PointerButton::Secondary);
        let after = texts(&ctx, &mut p);
        assert_eq!(new_texts(&before, &names(&after)), ["アートワーク…", "アートワークを変更…", "オンラインでアートワークを検索", "アルバムへ移動"]);
        click_stay(&ctx, &mut p, at(&after, "アルバムへ移動"), egui::PointerButton::Primary);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(pos2(5.0, 763.0))]);
        assert!(matches!(p.page, Page::Album(_)));
        p.go(Page::NowPlaying);
        for _ in 0..30 {
            frame(&ctx, &mut p, vec![]);
        }
        p.set_np_side(true);
        let t0 = Instant::now();
        while p.jacket.turning() {
            assert!(t0.elapsed() < Duration::from_secs(60));
            frame(&ctx, &mut p, vec![]);
            assert!(p.jacket.painted.is_none_or(|b| cover.expand(0.5).contains_rect(b)));
            std::thread::sleep(Duration::from_millis(5));
        }
        frame(&ctx, &mut p, vec![]);
        assert_eq!(p.jacket.shows, "songs");
        assert_eq!(p.np_hits.album_songs.iter().map(|r| (r.1.clone(), r.2)).collect::<Vec<_>>(), vec![(plain.clone(), true)]);
        assert!(p.jacket.bar.is_none(), "one song: nothing to scroll");
        realhires::i18n::set_thread_language("English");
        std::env::remove_var(realhires::coverart::SERVER_ENV);
        std::env::remove_var(realhires::musicbrainz::INTERVAL_ENV);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// One frame with `events`: every shape it painted (with its clip), in the order painted,
    /// and the pointer it asked for.
    fn painted(ctx: &egui::Context, p: &mut Player, events: Vec<egui::Event>) -> (Vec<(egui::Shape, Rect)>, egui::CursorIcon) {
        fn flat(s: &egui::Shape, clip: Rect, out: &mut Vec<(egui::Shape, Rect)>) {
            match s {
                egui::Shape::Vec(v) => v.iter().for_each(|x| flat(x, clip, out)),
                _ => out.push((s.clone(), clip)),
            }
        }
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), SCREEN)), events, ..Default::default() };
        let out = ctx.run_ui(input, |ui| p.ui(ui));
        let mut shapes = vec![];
        out.shapes.iter().for_each(|c| flat(&c.shape, c.clip_rect, &mut shapes));
        let cursor = out.platform_output.cursor_icon;
        out.drop_without_applying_deltas();
        (shapes, cursor)
    }

    /// A text shape's text, where it is and its colour.
    fn text_of(s: &egui::Shape) -> Option<(String, Rect, Color32)> {
        let egui::Shape::Text(t) = s else { return None };
        let color = t.override_text_color.or(t.galley.job.sections.first().map(|s| s.format.color)).unwrap_or(t.fallback_color);
        let color = if color == Color32::PLACEHOLDER { t.fallback_color } else { color };
        Some((t.galley.text().to_string(), t.visual_bounding_rect(), color))
    }

    /// What is drawn over the back (after its picture) that is neither a text nor the
    /// picture itself (its texture `back`): every rectangle with an outline, and every shape
    /// over the list of songs wider than a third of the back (a band, a line, a box).
    fn outlines(shapes: &[(egui::Shape, Rect)], cover: Rect, list: Rect, back: egui::TextureId) -> Vec<String> {
        let start = shapes
            .iter()
            .position(|(s, _)| matches!(s, egui::Shape::Rect(r) if r.fill_texture_id() == back && (r.rect.min - cover.min).length() < 0.5 && (r.rect.max - cover.max).length() < 0.5))
            .expect("the back's picture");
        let mut out = vec![];
        for (s, clip) in &shapes[start + 1..] {
            let b = s.visual_bounding_rect().intersect(*clip);
            if !b.is_positive() || !b.intersects(cover) || matches!(s, egui::Shape::Text(_)) || s.texture_id() == back {
                continue;
            }
            let stroked = matches!(s, egui::Shape::Rect(r) if r.stroke.width > 0.0 && r.stroke.color.a() > 0);
            if stroked || (b.intersects(list) && b.width() > cover.width() / 3.0) {
                let what = format!("{s:?}");
                out.push(format!("{b:?}: {}", &what[..what.len().min(160)]));
            }
        }
        out
    }

    /// 2.6, items 1 and 1b: the back of the turned jacket looks the same scrolled as not,
    /// with nothing but its picture and its texts over the songs (egui's scroll area drew its
    /// edge fades in the page's colour: a hard line under the album's title with a band
    /// below it, and the same at the bottom; the row under the pointer had a lighter
    /// rounded box), and the album's name and each artist's name on it are links, at
    /// 1024 x 768.
    #[test]
    fn jacket_26_the_back_has_no_outline_and_its_names_are_links() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        struct Animation;
        impl Drop for Animation {
            fn drop(&mut self) {
                std::env::remove_var(core::NO_ANIMATION_ENV);
            }
        }
        let _animation = Animation;
        realhires::i18n::set_thread_language("English");
        let tmp = std::env::temp_dir().join(format!("rhr-player-jacket26-{}", std::process::id()));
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
        std::env::set_var(core::NO_ANIMATION_ENV, "1"); // the turn takes no time: nothing is caught in flight
        // an album of two artists in one field; "Aurora Fields" has a song of her own, so the field is split
        let songs: Vec<String> = (1..=14).map(|n| song(&music, "Night Drive", &format!("Song Number {n}"), "June Harbor, Aurora Fields", n)).collect();
        song(&music, "Solo", "On My Own", "Aurora Fields", 1);
        for s in &songs {
            std::fs::write(realhires::lyrics::sidecar(s, ".txt"), "Words of the song\n").unwrap();
        }
        let cover_file = music.join("Night Drive").join("cover.png");
        ffmpeg(&["-f", "lavfi", "-i", "color=c=0x101060:s=300x300:d=1,drawbox=x=0:y=0:w=150:h=300:color=0xf0d020:t=fill", "-frames:v", "1", &cover_file.to_string_lossy()]);
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 15);
        let album = p.lib.albums.iter().find(|a| a.title == "Night Drive").cloned().unwrap();
        p.play_list(songs.clone(), Some(&songs[1]), "Night Drive");
        run_until(&ctx, &mut p, "playback", |p| p.engine.position().is_some());
        if p.is_playing() {
            p.toggle_play();
        }
        p.go(Page::NowPlaying);
        run_until(&ctx, &mut p, "the cover and its back", |p| p.jacket.ready(&album.key) && p.np_hits.cover.is_some());
        p.set_np_side(true);
        frame(&ctx, &mut p, vec![]);
        frame(&ctx, &mut p, vec![]);
        let cover = p.np_hits.cover.unwrap();
        assert_eq!((p.jacket.shows, p.jacket.painted, p.jacket.turning()), ("songs", Some(cover), false), "turned at once");
        let back = p.jacket.backs.get(&album.key).map(|b| b.tex.id()).expect("the back's picture");
        let list = p.jacket.list.expect("the back's list");
        assert!(cover.contains_rect(list), "{list:?} in {cover:?}");
        let layout = core::back_layout(cover.width().round() as i64);
        assert!(layout.rows < 14, "more songs than fit ({} rows)", layout.rows);

        // ---- 1: nothing but the picture and the texts over the songs, not scrolled ...
        let away = pos2(5.0, 763.0);
        let (shapes, _) = painted(&ctx, &mut p, vec![egui::Event::PointerMoved(away)]);
        assert_eq!(outlines(&shapes, cover, list, back), Vec::<String>::new(), "not scrolled");
        // (at the top nothing is scrolled under the title: only the bottom fades into the picture)
        let fades: Vec<Rect> = shapes.iter().filter(|(s, _)| matches!(s, egui::Shape::Mesh(m) if m.texture_id == back)).map(|(s, _)| s.visual_bounding_rect()).collect();
        assert!(fades.iter().all(|f| (f.bottom() - list.bottom()).abs() < 0.5), "{fades:?} {list:?}");
        assert_eq!(fades.len(), 1, "the songs below fade into the cover: {fades:?}");
        // ... and scrolled
        let over = pos2(cover.center().x, list.top() + layout.row_h as f32 * 1.5);
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(over)]);
        let middle = (p.jacket.scroll.1 - list.height()) / 2.0; // (about half of what can be scrolled)
        assert!(middle > layout.row_h as f32, "{:?} {list:?}", p.jacket.scroll);
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -middle),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        };
        frame(&ctx, &mut p, vec![wheel]);
        run_until(&ctx, &mut p, "the songs to scroll", |p| p.jacket.scroll.0 > layout.row_h as f32 * EDGE_FADE_ROWS);
        for _ in 0..40 {
            frame(&ctx, &mut p, vec![]); // (egui keeps scrolling for a few frames)
            std::thread::sleep(Duration::from_millis(5));
        }
        let (offset, content) = p.jacket.scroll;
        let fade = layout.row_h as f32 * EDGE_FADE_ROWS;
        assert!(offset >= fade && content - list.height() - offset >= fade, "scrolled, with songs above and below: {:?}", p.jacket.scroll);
        let (shapes, _) = painted(&ctx, &mut p, vec![egui::Event::PointerMoved(away)]);
        assert_eq!(outlines(&shapes, cover, list, back), Vec::<String>::new(), "scrolled");
        // the songs fade into the picture at both edges: the picture itself, from the list's edges
        let fades: Vec<Rect> = shapes.iter().filter(|(s, _)| matches!(s, egui::Shape::Mesh(m) if m.texture_id == back)).map(|(s, _)| s.visual_bounding_rect()).collect();
        assert_eq!(fades.len(), 1, "{fades:?}");
        let f = fades[0];
        assert!((f.top() - list.top()).abs() < 0.5 && (f.bottom() - list.bottom()).abs() < 0.5 && (f.width() - list.width()).abs() < 0.5, "{f:?} {list:?}");
        if let Some((egui::Shape::Mesh(m), _)) = shapes.iter().find(|(s, _)| matches!(s, egui::Shape::Mesh(m) if m.texture_id == back)) {
            for v in &m.vertices {
                // the same mapping as the back's picture, opaque at the list's edges and clear inside
                let uv = pos2((v.pos.x - cover.left()) / cover.width(), (v.pos.y - cover.top()) / cover.height());
                assert!((v.uv - uv).length() < 1e-4, "{v:?}");
                let edge = (v.pos.y - list.top()).abs() < 0.5 || (v.pos.y - list.bottom()).abs() < 0.5;
                assert_eq!(v.color, if edge { Color32::WHITE } else { Color32::TRANSPARENT }, "{v:?}");
            }
        }
        // the row under the pointer: no box, its number and time in white like its title
        let rows = p.np_hits.album_songs.clone();
        let row = rows.iter().find(|r| r.0.height() > layout.row_h as f32 - 1.0 && !r.2 && r.0.top() > list.top() + 2.0).cloned().expect("a whole row");
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(row.0.center())]);
        let (shapes, cursor) = painted(&ctx, &mut p, vec![]);
        assert_eq!(outlines(&shapes, cover, list, back), Vec::<String>::new(), "a row under the pointer");
        assert_ne!(cursor, egui::CursorIcon::PointingHand, "a row is not a link");
        let times: Vec<(String, Rect, Color32)> = shapes.iter().filter_map(|(s, _)| text_of(s)).filter(|t| t.0 == "0:06" && list.contains(t.1.center())).collect();
        let lit: Vec<&(String, Rect, Color32)> = times.iter().filter(|t| row.0.contains(t.1.center())).collect();
        assert_eq!(lit.len(), 1, "{times:?}");
        assert_eq!(lit[0].2, Color32::WHITE, "the time of the row under the pointer");
        assert!(times.iter().filter(|t| !row.0.contains(t.1.center())).all(|t| t.2.a() < 255), "the other rows' times stay grey: {times:?}");

        // ---- 1b: the album's name and each artist's name are links
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(away)]);
        let links = p.jacket.links.clone();
        use crate::pages::Link;
        assert_eq!(links.iter().map(|l| l.1.clone()).collect::<Vec<_>>(), vec![Link::Album, Link::Artist("June Harbor".into()), Link::Artist("Aurora Fields".into())]);
        assert!(links.iter().all(|l| cover.contains_rect(l.0) && l.0.bottom() <= list.top() + 0.5), "{links:?}");
        let link = |l: &Link| links.iter().find(|x| x.1 == *l).unwrap().0;
        let texts: Vec<(String, Rect, Color32)> = shapes.iter().filter_map(|(s, _)| text_of(s)).filter(|t| cover.contains(t.1.center())).collect();
        for (want, l) in [("Night Drive", Link::Album), ("June Harbor", Link::Artist("June Harbor".into())), ("Aurora Fields", Link::Artist("Aurora Fields".into()))] {
            assert!(texts.iter().any(|t| t.0 == want && link(&l).contains(t.1.center())), "{want} is drawn where its link is: {texts:?}");
        }
        // the hover look of every other name: underlined in its colour, the hand pointer
        for l in [Link::Album, Link::Artist("Aurora Fields".into())] {
            let r = link(&l);
            frame(&ctx, &mut p, vec![egui::Event::PointerMoved(r.center())]);
            let (shapes, cursor) = painted(&ctx, &mut p, vec![]);
            assert_eq!(cursor, egui::CursorIcon::PointingHand, "{l:?}");
            let under = shapes.iter().any(|(s, _)| matches!(s, egui::Shape::LineSegment { points, .. } if (points[0].x - r.left()).abs() < 0.5 && (points[1].x - r.right()).abs() < 0.5 && (points[0].y - (r.bottom() - 1.0)).abs() < 0.5));
            assert!(under, "{l:?} underlined under the pointer");
            assert_eq!(outlines(&shapes, cover, list, back), Vec::<String>::new());
        }
        // a click on the album's name opens the album, on an artist's name that artist
        click(&ctx, &mut p, link(&Link::Album).center());
        assert_eq!(p.page, Page::Album(album.key.clone()), "the album's name opens the album");
        for name in ["Aurora Fields", "June Harbor"] {
            p.go(Page::NowPlaying);
            for _ in 0..5 {
                frame(&ctx, &mut p, vec![]);
            }
            assert_eq!(p.jacket.shows, "songs", "the back stays chosen");
            let r = p.jacket.links.iter().find(|x| x.1 == Link::Artist(name.into())).map(|x| x.0).expect("the artist's link");
            click(&ctx, &mut p, r.center());
            assert_eq!(p.page, Page::Group("artists", name.into()), "{name}'s name opens their page");
        }
        // a right click on a name still opens the cover's menu
        p.go(Page::NowPlaying);
        for _ in 0..5 {
            frame(&ctx, &mut p, vec![]);
        }
        let before: Vec<String> = texts_now(&ctx, &mut p);
        click_stay(&ctx, &mut p, link(&Link::Album).center(), egui::PointerButton::Secondary);
        let after = texts_now(&ctx, &mut p);
        assert_eq!(new_texts(&before, &after), ["Cover…", "Change Cover…", "Search Cover Online", "Go to Album"]);
        assert_eq!(p.page, Page::NowPlaying, "a right click is not a click");
        frame(&ctx, &mut p, vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn texts_now(ctx: &egui::Context, p: &mut Player) -> Vec<String> {
        names(&texts(ctx, p))
    }

    fn song_on_disc(dir: &std::path::Path, album: &str, title: &str, n: u32, disc: u32) -> String {
        let d = dir.join(album);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join(format!("{disc}-{n:02} {title}.flac"));
        let src = format!("sine=frequency={}:sample_rate=8000:duration=6", 300 + 20 * n + 100 * disc);
        let meta = [format!("title={title}"), "artist=Two Rivers".into(), format!("album={album}"), format!("track={n}"), format!("disc={disc}/2")];
        let mut args: Vec<&str> = vec!["-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        let out = f.to_string_lossy().into_owned();
        args.push(&out);
        ffmpeg(&args);
        out
    }

    #[test]
    fn jacket_26_several_discs_by_the_rule_of_1an() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        struct Animation;
        impl Drop for Animation {
            fn drop(&mut self) {
                std::env::remove_var(core::NO_ANIMATION_ENV);
            }
        }
        let _animation = Animation;
        realhires::i18n::set_thread_language("English");
        let tmp = std::env::temp_dir().join(format!("rhr-player-discs26-{}", std::process::id()));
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
        std::env::set_var(core::NO_ANIMATION_ENV, "1");
        let one: Vec<String> = ["Morning", "Noon", "Evening"].iter().zip(1..).map(|(t, n)| song_on_disc(&music, "Double", t, n, 1)).collect();
        let two: Vec<String> = ["Night", "Dawn"].iter().zip(1..).map(|(t, n)| song_on_disc(&music, "Double", t, n, 2)).collect();
        let solo = song(&music, "Single", "Alone", "Two Rivers", 1);
        for (folder, colour) in [("Double", "0x206040"), ("Single", "0x602040")] {
            let file = music.join(folder).join("cover.png");
            ffmpeg(&["-f", "lavfi", "-i", &format!("color=c={colour}:s=300x300:d=1"), "-frames:v", "1", &file.to_string_lossy()]);
        }
        let mut cfg = Settings::default();
        cfg.library_folders = vec![music.to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 6);
        let album = p.lib.albums.iter().find(|a| a.title == "Double").cloned().unwrap();
        let all: Vec<String> = one.iter().chain(&two).cloned().collect();
        p.play_list(all.clone(), Some(&one[1]), "Double");
        run_until(&ctx, &mut p, "playback", |p| p.engine.position().is_some());
        if p.is_playing() {
            p.toggle_play();
        }
        p.go(Page::NowPlaying);
        run_until(&ctx, &mut p, "the cover and its back", |p| p.jacket.ready(&album.key) && p.np_hits.cover.is_some());
        p.set_np_side(true);
        let rows = |p: &Player| p.np_hits.album_songs.iter().map(|r| r.1.clone()).collect::<Vec<_>>();
        // the disc of the song playing, its number next to the album's name
        let t = texts(&ctx, &mut p);
        assert_eq!(rows(&p), one, "only disc 1's songs");
        let (label, disc, discs) = p.jacket.disc.clone().expect("the disc next to the name");
        assert_eq!((disc, discs.as_slice()), (1, &[1, 2][..]));
        let cover = p.np_hits.cover.unwrap();
        let on_back = |text: &str| t.iter().find(|x| x.0 == text && cover.contains(x.1.center())).unwrap_or_else(|| panic!("no {text:?} on the back: {:?}", names(&t))).1;
        let (title, shown) = (on_back("Double"), on_back("Disc 1"));
        assert!(shown.left() > title.right() && (shown.center().y - title.center().y).abs() < 4.0, "next to the name: {shown:?} {title:?}");
        assert!(label.contains(shown.center()), "{label:?} {shown:?}");
        assert!(cover.contains_rect(label), "inside the cover");
        assert!(p.jacket.links.iter().all(|(r, _)| !r.intersects(label)), "not over the album's name");
        // a click opens the menu of the discs; disc 2 shows its songs, the song playing goes on
        click_stay(&ctx, &mut p, label.center(), egui::PointerButton::Primary);
        let t = texts(&ctx, &mut p);
        let item = t.iter().rev().find(|x| x.0 == "Disc 2").expect("the menu lists Disc 2").1;
        click(&ctx, &mut p, item.center());
        frame(&ctx, &mut p, vec![]);
        assert_eq!(rows(&p), two, "disc 2's songs");
        assert_eq!(p.jacket.disc.as_ref().map(|d| d.1), Some(2));
        assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(one[1].clone()), "the song playing goes on");
        assert!(p.np_songs, "the back stays turned");
        assert!(texts_now(&ctx, &mut p).contains(&"Disc 2".to_string()));
        // a double-click plays a song of disc 2, with the whole album as the list
        for _ in 0..30 {
            frame(&ctx, &mut p, vec![]);
        }
        let row = p.np_hits.album_songs[1].0.center();
        frame(&ctx, &mut p, vec![egui::Event::PointerMoved(row)]);
        for pressed in [true, false, true, false] {
            frame(&ctx, &mut p, vec![button(row, egui::PointerButton::Primary, pressed)]);
        }
        run_until(&ctx, &mut p, "Dawn", |p| p.now.as_ref().is_some_and(|n| n.path == two[1]));
        if p.is_playing() {
            p.toggle_play();
        }
        assert_eq!(p.queue_name, "Double");
        frame(&ctx, &mut p, vec![]);
        assert_eq!(rows(&p), two);
        assert_eq!(p.np_hits.album_songs.iter().filter(|r| r.2).map(|r| r.1.clone()).collect::<Vec<_>>(), vec![two[1].clone()]);
        // a song of disc 1 playing again shows disc 1 again
        p.play_list(all.clone(), Some(&one[0]), "Double");
        run_until(&ctx, &mut p, "Morning", |p| p.now.as_ref().is_some_and(|n| n.path == one[0]));
        if p.is_playing() {
            p.toggle_play();
        }
        frame(&ctx, &mut p, vec![]);
        assert_eq!(rows(&p), one);
        // Japanese: the disc in its own words
        realhires::i18n::set_thread_language("日本語");
        assert!(texts_now(&ctx, &mut p).contains(&"ディスク1".to_string()));
        realhires::i18n::set_thread_language("English");
        // an album of one disc shows no number
        p.play_list(vec![solo.clone()], Some(&solo), "Single");
        run_until(&ctx, &mut p, "Alone", |p| p.now.as_ref().is_some_and(|n| n.path == solo));
        if p.is_playing() {
            p.toggle_play();
        }
        let single = p.lib.albums.iter().find(|a| a.title == "Single").map(|a| a.key.clone()).unwrap();
        run_until(&ctx, &mut p, "the single's back", |p| p.jacket.ready(&single) && !p.np_hits.album_songs.is_empty());
        assert_eq!(rows(&p), vec![solo.clone()]);
        assert!(p.jacket.disc.is_none());
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
