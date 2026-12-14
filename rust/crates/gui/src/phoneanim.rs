//! APK 1.1: a phone's animations (the user's report on 1.0 of 2026-12-14: "No animations").
//!
//! A page opened from another one slides in from the right while it fades in, Back slides the
//! page it returns to in from the left, and a tab fades in (`page_shift()`, used by
//! `Player::phone_ui()`). The full-screen player slides up from the foot when it opens and down
//! again when it is left (`player_slide()`, `player_over()`): while it opens it is drawn in an
//! area of its own over the page, moved down by what is left of the slide; while it leaves, its
//! colour and cover (`Ghost`, kept by the players each frame) slide away over the page. The
//! jacket's turn has its own animation (`jacket.rs`), now also over a phone's seamless cover.
//!
//! None of it runs with `$REALHIRES_NO_ANIMATION` set or in the tests, which never depend on
//! catching an animation.

use std::time::Instant;

use egui::{pos2, vec2, Color32, Order, Rect, Ui};

use crate::look::Palette;
use crate::player::Player;

/// How long a page's slide takes.
pub const PAGE_MS: f32 = 220.0;
/// How long the full-screen player takes to slide up or down.
pub const PLAYER_MS: f32 = 260.0;
/// How far a page slides in, as a share of the page's width.
pub const PAGE_SHIFT: f32 = 0.28;

/// True when the phone animates (not in the tests, not with `$REALHIRES_NO_ANIMATION`).
pub fn on() -> bool {
    !cfg!(test) && std::env::var_os(realhires::jacket::NO_ANIMATION_ENV).is_none_or(|v| v.is_empty())
}

/// An ease-out curve: fast at first, settling at the end (`t` from 0 to 1).
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// The full-screen player's colour and cover as last drawn, for its slide down when it is left.
#[derive(Clone, Copy)]
pub struct Ghost {
    pub top: Color32,
    pub bottom: Color32,
    pub cover: Option<egui::TextureId>,
    /// where the cover fades into the colour (`phoneplayer::seamless_rect()`)
    pub fade_end: f32,
}

#[derive(Default)]
pub struct Anim {
    /// the page, the depth of the Back list and whether More was open, as last drawn
    last: Option<(crate::player::Page, usize, bool)>,
    /// a page's slide: when it began and its direction (1 from the right, -1 from the left,
    /// 0 a fade only)
    page: Option<(Instant, f32)>,
    /// whether the full-screen player was open in the last frame
    player_was: bool,
    /// the player's slide: when it began and whether it opens
    player: Option<(Instant, bool)>,
    pub ghost: Option<Ghost>,
}

impl Player {
    /// The page's sideways shift (points) and its opacity in this frame, starting a slide when
    /// the page changed since the last frame.
    pub(crate) fn page_shift(&mut self, ctx: &egui::Context, width: f32) -> (f32, f32) {
        let now = (self.page.clone(), self.back.len(), self.phone.more);
        let anim = &mut self.phone.anim;
        if let Some(last) = &anim.last {
            if *last != now && on() {
                let dir = if now.1 > last.1 {
                    1.0
                } else if now.1 < last.1 {
                    -1.0
                } else {
                    0.0
                };
                anim.page = Some((Instant::now(), dir));
            }
        }
        anim.last = Some(now);
        let Some((since, dir)) = anim.page else { return (0.0, 1.0) };
        let t = since.elapsed().as_secs_f32() * 1000.0 / PAGE_MS;
        if t >= 1.0 {
            anim.page = None;
            return (0.0, 1.0);
        }
        ctx.request_repaint();
        let e = ease_out(t);
        (dir * (1.0 - e) * width * PAGE_SHIFT, 0.25 + 0.75 * e)
    }

    /// How much of the full-screen player is still hidden below the foot (0 to 1) while it
    /// slides up or down, starting a slide when it opened or was left since the last frame;
    /// None when it does not move.
    pub(crate) fn player_slide(&mut self, ctx: &egui::Context) -> Option<f32> {
        let open = self.full_screen.is_some();
        let anim = &mut self.phone.anim;
        if open != anim.player_was {
            anim.player_was = open;
            // (leaving needs the colour and the cover it was drawn with)
            anim.player = (on() && (open || anim.ghost.is_some())).then(|| (Instant::now(), open));
        }
        let (since, opens) = anim.player?;
        if opens != open {
            anim.player = None;
            return None;
        }
        let t = since.elapsed().as_secs_f32() * 1000.0 / PLAYER_MS;
        if t >= 1.0 {
            anim.player = None;
            return None;
        }
        ctx.request_repaint();
        let e = ease_out(t);
        Some(if opens { 1.0 - e } else { e })
    }

    /// The full-screen player over the page while it slides: itself while it opens (it takes
    /// no taps until it is up), its colour and cover while it leaves.
    pub(crate) fn player_over(&mut self, ctx: &egui::Context, pal: &Palette, hidden: f32) {
        let screen = ctx.viewport_rect();
        let safe = ctx.content_rect();
        let dy = hidden * screen.height();
        let opening = self.full_screen.is_some();
        let ghost = self.phone.anim.ghost;
        let shown = egui::Area::new(egui::Id::new("phone-player-slide"))
            .order(Order::Middle)
            .fixed_pos(screen.min)
            .constrain(false)
            .interactable(false)
            .show(ctx, |ui| {
                let p = crate::phone::painter_in(ui, screen);
                if opening {
                    p.rect_filled(screen, 0.0, self.full_screen_background(pal));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(safe).id_salt("phone-player-slide-body"), |ui| {
                        ui.set_clip_rect(screen);
                        self.full_screen_ui(ui, pal);
                    });
                } else if let Some(g) = ghost {
                    paint_ghost(ui, &p, screen, &g);
                }
            });
        ctx.set_transform_layer(shown.response.layer_id, egui::emath::TSTransform::from_translation(vec2(0.0, dy)));
    }
}

/// The leaving player's colour and cover over the whole screen.
fn paint_ghost(ui: &Ui, p: &egui::Painter, screen: Rect, g: &Ghost) {
    crate::phoneplayer::gradient(p, screen, &[(0.0, g.top), (1.0, g.bottom)]);
    if let Some(tex) = g.cover {
        let rect = crate::phoneplayer::seamless_rect(screen, g.fade_end);
        let shape = egui::epaint::RectShape::filled(rect, egui::CornerRadius::ZERO, Color32::WHITE)
            .with_texture(tex, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        p.add(shape);
        crate::phoneplayer::cover_fade(p, rect, g.top);
    }
    let _ = ui;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_starts_fast_and_settles() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(2.0), 1.0);
        assert!(ease_out(0.25) > 0.5, "most of the way after a quarter of the time");
        assert!(ease_out(0.5) < ease_out(0.6));
        // the tests themselves never animate
        assert!(!on());
    }
}
