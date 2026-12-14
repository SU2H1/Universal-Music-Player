//! 2.28 (the user's ask of 2026-12-10: a profile picks its own picture or one of a set of
//! premade pictures; without either, the first letter of its name, as before): a profile's
//! picture everywhere it is shown (`paint_avatar()`), and the Profile Picture window.
//!
//! * The premade pictures (`realhires::profiles::PREMADE`) are drawn here, in white on the
//!   profile's colour, from circles, bars and lines: none is an image from anywhere else.
//! * A picture of the user's own is made square and kept beside profiles.json
//!   (`profiles::save_picture()`); it is shown cut to a circle, as a texture read once per
//!   change (`Player::profile_texture()`).
//! * The window (Picture… on Settings → Profiles and Change Picture… in the profile button's
//!   menu) changes the picture at once: Choose a Picture…, a premade one, or Use the First
//!   Letter.

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

use egui::epaint::Vertex;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2};
use realhires::i18n::{self, tr_text};
use realhires::profiles::{self, Profile, OWN_PICTURE, PREMADE};
use realhires::tr;

use crate::look::{self, Palette};
use crate::player::Player;
use crate::phone::PhonePage;

/// The Profile Picture window (one at a time).
pub struct PictureWin {
    /// the profile whose picture is changed
    pub id: String,
    /// what went wrong (shown in the window)
    pub message: String,
    /// where its parts were drawn last (tests): "choose", "letter", "premade:<key>"
    pub hits: HashMap<String, Rect>,
}

/// A circle of `radius` filled with a texture (a profile's own picture).
fn circle_image(painter: &Painter, c: Pos2, r: f32, tex: &egui::TextureHandle) {
    let mut mesh = egui::Mesh::with_texture(tex.id());
    mesh.vertices.push(Vertex { pos: c, uv: pos2(0.5, 0.5), color: Color32::WHITE });
    let n = 72u32;
    for i in 0..n {
        let (s, co) = (i as f32 / n as f32 * TAU).sin_cos();
        mesh.vertices.push(Vertex { pos: c + vec2(co, s) * r, uv: pos2(0.5 + co * 0.5, 0.5 + s * 0.5), color: Color32::WHITE });
    }
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(Shape::mesh(mesh));
}

/// A shape that is not convex but can be seen whole from `mid` (a star, a heart), filled as
/// triangles from there.
fn fan(painter: &Painter, mid: Pos2, pts: &[Pos2], color: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(mid, color);
    for q in pts {
        mesh.colored_vertex(*q, color);
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    painter.add(Shape::mesh(mesh));
}

/// A premade picture (`PREMADE`) in a circle of `r` around `c`: `ink` on `bg`.
pub fn paint_premade(painter: &Painter, c: Pos2, r: f32, key: &str, bg: Color32, ink: Color32) {
    let at = |x: f32, y: f32| c + vec2(x * r, y * r);
    let line = |w: f32| Stroke::new((w * r).max(1.0), ink);
    match key {
        "record" => {
            painter.circle_filled(c, 0.74 * r, Color32::from_black_alpha(215));
            for g in [0.64, 0.54, 0.44] {
                painter.circle_stroke(c, g * r, Stroke::new((0.025 * r).max(0.6), Color32::from_white_alpha(55)));
            }
            painter.circle_filled(c, 0.27 * r, bg);
            painter.circle_stroke(c, 0.27 * r, Stroke::new((0.03 * r).max(0.8), ink));
            painter.circle_filled(c, 0.06 * r, ink);
        }
        "notes" => {
            painter.circle_filled(at(-0.3, 0.33), 0.17 * r, ink);
            painter.circle_filled(at(0.3, 0.2), 0.17 * r, ink);
            painter.rect_filled(Rect::from_min_max(at(-0.17, -0.42), at(-0.08, 0.33)), 0.0, ink);
            painter.rect_filled(Rect::from_min_max(at(0.43, -0.55), at(0.52, 0.2)), 0.0, ink);
            painter.add(Shape::convex_polygon(vec![at(-0.17, -0.42), at(0.52, -0.55), at(0.52, -0.36), at(-0.17, -0.23)], ink, Stroke::NONE));
        }
        "headphones" => {
            let band: Vec<Pos2> = (0..=32)
                .map(|i| {
                    let t = PI + PI * i as f32 / 32.0;
                    at(0.46 * t.cos(), 0.08 + 0.5 * t.sin())
                })
                .collect();
            painter.add(Shape::line(band, line(0.1)));
            for side in [-1.0f32, 1.0] {
                let (x0, x1) = if side < 0.0 { (-0.6, -0.3) } else { (0.3, 0.6) };
                painter.rect_filled(Rect::from_min_max(at(x0, 0.02), at(x1, 0.5)), CornerRadius::same((0.1 * r) as u8), ink);
            }
        }
        "equalizer" => {
            let heights = [0.45, 0.85, 0.6, 1.0, 0.4];
            for (i, h) in heights.iter().enumerate() {
                let x = -0.5 + 0.25 * i as f32;
                let top = 0.48 - 0.95 * h;
                painter.rect_filled(Rect::from_min_max(at(x - 0.075, top), at(x + 0.075, 0.48)), CornerRadius::same((0.06 * r) as u8), ink);
            }
        }
        "wave" => {
            let pts: Vec<Pos2> = (0..=64)
                .map(|i| {
                    let t = i as f32 / 64.0;
                    let x = -0.66 + 1.32 * t;
                    let env = (PI * t).sin();
                    at(x, -0.42 * env * (t * 5.0 * TAU).sin())
                })
                .collect();
            painter.add(Shape::line(pts, line(0.08)));
        }
        "cassette" => {
            painter.rect_filled(Rect::from_min_max(at(-0.62, -0.4), at(0.62, 0.4)), CornerRadius::same((0.1 * r) as u8), ink);
            painter.rect_filled(Rect::from_min_max(at(-0.44, -0.26), at(0.44, 0.08)), CornerRadius::same((0.08 * r) as u8), bg);
            for x in [-0.22, 0.22] {
                painter.circle_filled(at(x, -0.09), 0.1 * r, ink);
                painter.circle_filled(at(x, -0.09), 0.04 * r, bg);
            }
            painter.add(Shape::convex_polygon(vec![at(-0.34, 0.4), at(-0.26, 0.2), at(0.26, 0.2), at(0.34, 0.4)], bg, Stroke::NONE));
        }
        "star" => {
            let pts: Vec<Pos2> = (0..10)
                .map(|i| {
                    let t = -PI / 2.0 + i as f32 * PI / 5.0;
                    let k = if i % 2 == 0 { 0.62 } else { 0.26 };
                    at(k * t.cos(), 0.05 + k * t.sin())
                })
                .collect();
            fan(painter, at(0.0, 0.05), &pts, ink);
        }
        "moon" => {
            painter.circle_filled(at(-0.06, 0.04), 0.5 * r, ink);
            painter.circle_filled(at(0.18, -0.14), 0.43 * r, bg);
            painter.circle_filled(at(0.36, 0.32), 0.05 * r, ink);
            painter.circle_filled(at(0.48, 0.02), 0.035 * r, ink);
        }
        "sun" => {
            painter.circle_filled(c, 0.28 * r, ink);
            for i in 0..8 {
                let (s, co) = (i as f32 * TAU / 8.0).sin_cos();
                painter.line_segment([at(0.4 * co, 0.4 * s), at(0.6 * co, 0.6 * s)], line(0.08));
                painter.circle_filled(at(0.4 * co, 0.4 * s), 0.04 * r, ink);
                painter.circle_filled(at(0.6 * co, 0.6 * s), 0.04 * r, ink);
            }
        }
        "speaker" => {
            painter.rect_filled(Rect::from_min_max(at(-0.4, -0.6), at(0.4, 0.6)), CornerRadius::same((0.08 * r) as u8), ink);
            painter.circle_filled(at(0.0, 0.2), 0.26 * r, bg);
            painter.circle_filled(at(0.0, 0.2), 0.1 * r, ink);
            painter.circle_filled(at(0.0, -0.33), 0.1 * r, bg);
        }
        "heart" => {
            let pts: Vec<Pos2> = (0..60)
                .map(|i| {
                    let t = i as f32 / 60.0 * TAU;
                    let x = 16.0 * t.sin().powi(3);
                    let y = 13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
                    at(x / 28.0, -y / 28.0 + 0.04)
                })
                .collect();
            fan(painter, at(0.0, 0.0), &pts, ink);
        }
        "planet" => {
            let tilt = -0.35f32;
            let ring = |from: f32, to: f32| -> Vec<Pos2> {
                (0..=32)
                    .map(|i| {
                        let t = from + (to - from) * i as f32 / 32.0;
                        let (x, y) = (0.66 * t.cos(), 0.2 * t.sin());
                        at(x * tilt.cos() - y * tilt.sin(), x * tilt.sin() + y * tilt.cos())
                    })
                    .collect()
            };
            painter.add(Shape::line(ring(PI, TAU), line(0.07)));
            painter.circle_filled(c, 0.34 * r, ink);
            painter.add(Shape::line(ring(-0.05, PI + 0.05), Stroke::new((0.13 * r).max(1.0), bg)));
            painter.add(Shape::line(ring(0.0, PI), line(0.07)));
        }
        _ => {}
    }
}

/// A profile's picture: its own picture, a premade one or the first letter of its name, in
/// a circle; `ring` outlines it (the profile in use on Who's Listening?).
pub fn paint_avatar(painter: &Painter, center: Pos2, radius: f32, p: &Profile, ring: Option<Color32>, own: Option<&egui::TextureHandle>) {
    let bg = look::parse_hex(&p.colour);
    painter.circle_filled(center, radius, bg);
    match (p.picture.as_str(), own) {
        (OWN_PICTURE, Some(tex)) => circle_image(painter, center, radius, tex),
        (key, _) if PREMADE.iter().any(|(k, _)| *k == key) => paint_premade(painter, center, radius, key, bg, Color32::WHITE),
        _ => {
            painter.text(center, Align2::CENTER_CENTER, p.initial(), FontId::proportional(radius * 0.95), Color32::WHITE);
        }
    }
    if let Some(c) = ring {
        painter.circle_stroke(center, radius + 3.0, Stroke::new(2.5, c));
    }
}

fn texture(ctx: &egui::Context, name: &str, png: &[u8]) -> Option<egui::TextureHandle> {
    let rgba = image::load_from_memory(png).ok()?.to_rgba8();
    let img = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
    Some(ctx.load_texture(name, img, egui::TextureOptions::LINEAR))
}

impl Player {
    /// A profile's own picture as a texture (None without one), read once per change.
    pub fn profile_texture(&mut self, p: &Profile) -> Option<egui::TextureHandle> {
        if p.picture != OWN_PICTURE {
            return None;
        }
        if let Some(t) = self.profiles.pictures.get(&p.id) {
            return t.clone();
        }
        let tex = std::fs::read(profiles::picture_file(&p.id)).ok().and_then(|d| texture(&self.ctx, &format!("profile-picture-{}", p.id), &d));
        self.profiles.pictures.insert(p.id.clone(), tex.clone());
        tex
    }

    /// Draw profile `p`'s picture.
    pub fn paint_profile(&mut self, painter: &Painter, center: Pos2, radius: f32, p: &Profile, ring: Option<Color32>) {
        let own = self.profile_texture(p);
        paint_avatar(painter, center, radius, p, ring, own.as_ref());
    }

    /// Open the Profile Picture window for profile `id`.
    pub fn open_profile_picture(&mut self, id: &str) {
        if self.profiles.list.get(id).is_some() {
            self.profiles.picture_win = Some(PictureWin { id: id.to_string(), message: String::new(), hits: HashMap::new() });
        }
    }

    /// Give profile `id` a premade picture (a key of `PREMADE`) or, with "", its first letter.
    pub fn set_profile_picture(&mut self, id: &str, picture: &str) {
        if self.profiles.list.set_picture(id, picture) {
            self.profiles.pictures.remove(id);
            self.save_profiles();
        }
    }

    /// Choose a Picture… with a file (the file dialog's answer; tests call it): the profile's
    /// own picture from now on.  Err: why not (also shown in the window).
    pub fn choose_profile_picture(&mut self, id: &str, path: &std::path::Path) -> Result<(), String> {
        let result = std::fs::read(path)
            .map_err(|_| profiles::UNREADABLE_PICTURE.to_string())
            .and_then(|d| profiles::save_picture(id, &d))
            .map(|_| ())
            .map_err(|e| tr_text(&e).to_string());
        match &result {
            Ok(_) => {
                self.profiles.list.set_picture(id, OWN_PICTURE);
                self.profiles.pictures.remove(id);
                self.save_profiles();
                realhires::applog::info("Profiles", "A profile got a picture of its own.");
            }
            Err(e) => {
                realhires::applog::warning("Profiles", &format!("A profile's picture could not be used: {e}"));
            }
        }
        if let Some(w) = self.profiles.picture_win.as_mut() {
            w.message = result.as_ref().err().cloned().unwrap_or_default();
        }
        result
    }
}

/// The Profile Picture window; returns whether it is open.
pub fn picture_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    let Some(id) = p.profiles.picture_win.as_ref().map(|w| w.id.clone()) else { return false };
    let Some(prof) = p.profiles.list.get(&id).cloned() else {
        p.profiles.picture_win = None;
        return false;
    };
    let own = p.profile_texture(&prof);
    let message = p.profiles.picture_win.as_ref().map(|w| w.message.clone()).unwrap_or_default();
    let screen = ctx.content_rect();
    let mut open = true;
    let mut pick: Option<String> = None;
    let mut choose = false;
    let mut hits: HashMap<String, Rect> = HashMap::new();
    let bg = look::parse_hex(&prof.colour);
    egui::Window::new(tr!("Profile Picture"))
        .id(egui::Id::new("profile-picture"))
        
        .collapsible(false)
        .resizable(false)
        .max_size(screen.size() - vec2(20.0, 40.0))
        .constrain_to(screen)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .phone_page(ctx, &mut open, tr!("Profile Picture"))
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(screen.height() - 140.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
                    paint_avatar(ui.painter(), rect.center(), 40.0, &prof, None, own.as_ref());
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&prof.name).font(look::title(18.0)).color(pal.text));
                        ui.label(RichText::new(tr!("Choose a picture of your own, or one of these.")).color(pal.secondary));
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            let r = ui.button(tr!("Choose a Picture…"));
                            hits.insert("choose".into(), r.rect);
                            if r.clicked() {
                                choose = true;
                            }
                            let letter = !prof.picture.is_empty();
                            let r = ui.add_enabled(letter, egui::Button::new(tr!("Use the First Letter")));
                            hits.insert("letter".into(), r.rect);
                            if r.clicked() {
                                pick = Some(String::new());
                            }
                        });
                    });
                });
                if !message.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&message).color(pal.verdict_error)).wrap());
                }
                ui.add_space(10.0);
                let per_row = 6usize;
                for row in PREMADE.chunks(per_row) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (key, name) in row {
                            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::click());
                            let chosen = prof.picture == *key;
                            if resp.hovered() || chosen {
                                ui.painter().rect_filled(rect, CornerRadius::same(10), if chosen { pal.selection } else { pal.row_hover });
                            }
                            let c = rect.center();
                            ui.painter().circle_filled(c, 26.0, bg);
                            paint_premade(ui.painter(), c, 26.0, key, bg, Color32::WHITE);
                            if chosen {
                                ui.painter().circle_stroke(c, 29.0, Stroke::new(2.0, pal.accent));
                            }
                            hits.insert(format!("premade:{key}"), rect);
                            if resp.on_hover_text(i18n::tr(name)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                pick = Some(key.to_string());
                            }
                        }
                    });
                }
            });
        });
    if let Some(w) = p.profiles.picture_win.as_mut() {
        w.hits = hits;
    }
    if let Some(pic) = pick {
        p.set_profile_picture(&id, &pic);
        if let Some(w) = p.profiles.picture_win.as_mut() {
            w.message.clear();
        }
    }
    let pictures = ["jpg", "jpeg", "png", "webp", "bmp", "gif"];
    let file = crate::folderbrowse::file(ctx, choose, "profile-picture", tr!("Choose a picture"), &pictures, || {
        crate::filepick::FileDialog::new().set_title(tr!("Choose a picture")).add_filter(tr!("Pictures"), &pictures).pick_file()
    });
    if let Some(path) = file {
        let _ = p.choose_profile_picture(&id, &path);
    }
    let esc = p.name_dialog.is_none() && p.confirm.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if !open || esc {
        p.profiles.picture_win = None;
    }
    true
}
