//! 2.12 (the user's ask of 2026-12-09: "Make it so you can choose themes, like if you
//! imported themes you can easily switch from one to another or go back to default or the
//! one you were using earlier"): Settings → Appearance → Themes starts with every theme as
//! a tile in its own colours (Match the system, the built-in ones, the user's own and those
//! of the themes folder), the one in use outlined; a click uses it at once.  Use the Default
//! Theme goes back to the settings' default (Match the system), and Back to <theme> to the
//! theme used before the one in use (`PlayerState::previous_theme`, kept by `theme_tick()`
//! whichever way the theme was changed: a tile, the Theme menu, a layout's style, Import).
//! 2.28: a click brings the theme's layout too (`pick_theme()`).

use egui::{pos2, vec2, Color32, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use realhires::i18n;
use realhires::settings::Settings;
use realhires::themes::{self, Theme};
use realhires::tr;

use crate::look::{self, parse_hex, Palette};
use crate::player::Player;

/// A tile's size.
const TILE: egui::Vec2 = vec2(132.0, 76.0);

/// A theme's name as shown: the built-in themes' English names translated, the user's own kept.
pub fn shown_name(name: &str) -> String {
    if name == themes::SYSTEM || themes::builtin(name).is_some() {
        i18n::tr(name).to_string()
    } else {
        name.to_string()
    }
}

impl Player {
    /// Every frame: when the theme in use has changed (however), the one used before it is
    /// kept as the previous theme (saved in player.json).
    pub(crate) fn theme_tick(&mut self) {
        if self.scanner.cfg.theme == self.theme_seen {
            return;
        }
        let before = std::mem::replace(&mut self.theme_seen, self.scanner.cfg.theme.clone());
        // (the first frame only learns the theme the app started with)
        if !before.is_empty() && self.state.previous_theme != before {
            self.state.previous_theme = before;
            self.save_state();
        }
    }

    /// The theme to go back to: the previous one, while it still exists and is not in use.
    pub fn previous_theme(&self) -> Option<String> {
        let prev = &self.state.previous_theme;
        let known = prev == themes::SYSTEM || themes::builtin(prev).is_some() || self.all_themes().iter().any(|t| &t.name == prev);
        (!prev.is_empty() && known && *prev != self.scanner.cfg.theme).then(|| prev.clone())
    }

    /// Settings → Appearance → Themes: the tiles, Use the Default Theme and Back to <theme>.
    pub(crate) fn theme_switcher(&mut self, ui: &mut Ui, pal: &Palette) {
        self.theme_tiles.clear();
        self.theme_buttons.clear();
        let all = self.all_themes();
        let mut names = themes::names(&all);
        let mut seen = std::collections::HashSet::new();
        names.retain(|n| seen.insert(n.clone()));
        let in_use = self.scanner.cfg.theme.clone();
        let dark_now = ui.ctx().global_style().visuals.dark_mode;
        ui.label(RichText::new(tr!("Click a theme to use it. Imported themes and those in the themes folder are here too.")).color(pal.secondary));
        ui.add_space(4.0);
        let mut picked: Option<String> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
            for name in &names {
                // 2.28: an id of its own (not the next automatic one), so a click lands on the
                // tile under the pointer even when the page above it changed since the last frame
                let (rect, _) = ui.allocate_exact_size(TILE, Sense::hover());
                let resp = ui.interact(rect, ui.scope_id().with(("theme-tile", name)), Sense::click());
                if ui.is_rect_visible(rect) {
                    let p = ui.painter();
                    if name == themes::SYSTEM {
                        // light and dark side by side: the system decides
                        let light = themes::resolve("Light", false, &all);
                        let dark = themes::resolve("Dark", true, &all);
                        let half = Rect::from_min_max(rect.min, pos2(rect.center().x, rect.max.y));
                        tile(p, half, &light, egui::CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 });
                        let half = Rect::from_min_max(pos2(rect.center().x, rect.min.y), rect.max);
                        tile(p, half, &dark, egui::CornerRadius { nw: 0, sw: 0, ne: 8, se: 8 });
                        // the name on a light strip across both halves, so all of it reads
                        let strip = Rect::from_min_max(pos2(rect.min.x, rect.bottom() - 26.0), rect.max);
                        p.rect_filled(strip, egui::CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 }, parse_hex(light.color("background")));
                        label(ui, rect, rect.min.x + 8.0, &shown_name(name), &light);
                    } else {
                        let t = themes::resolve(name, dark_now, &all);
                        tile(p, rect, &t, egui::CornerRadius::same(8));
                        label(ui, rect, rect.min.x + (rect.width() * 0.18).min(20.0) + 6.0, &shown_name(name), &t);
                    }
                    let (width, color) = if *name == in_use {
                        (3.0, pal.accent)
                    } else if resp.hovered() {
                        (2.0, pal.secondary)
                    } else {
                        (1.0, pal.separator)
                    };
                    ui.painter().rect_stroke(rect, 8, Stroke::new(width, color), StrokeKind::Outside);
                }
                let resp = resp.on_hover_text(if *name == in_use { tr!("In use") } else { tr!("Use this theme") });
                if resp.clicked() && *name != in_use {
                    picked = Some(name.clone());
                }
                self.theme_tiles.push((name.clone(), rect));
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let default = Settings::default().theme;
            let b = ui
                .add_enabled(in_use != default, egui::Button::new(tr!("Use the Default Theme")))
                .on_hover_text(tr!("{theme}: light or dark, as the system is", theme = shown_name(&default)));
            self.theme_buttons.push(("default", b.rect));
            if b.clicked() {
                picked = Some(default);
            }
            if let Some(prev) = self.previous_theme() {
                let b = ui
                    .button(tr!("Back to {theme}", theme = shown_name(&prev)))
                    .on_hover_text(tr!("The theme you used before this one"));
                self.theme_buttons.push(("previous", b.rect));
                if b.clicked() {
                    picked = Some(prev);
                }
            }
        });
        if let Some(name) = picked {
            self.pick_theme(&name);
        }
    }

    /// 2.28 (the user's ask of 2026-12-10: "If user clicks on theme's everything should match,
    /// not just colour, placement of each UI"): a theme clicked here (a tile, Use the Default
    /// Theme, Back to …) brings its layout too: Mainstream, Ethical and Skin Head their own,
    /// the other built-in themes and Match the system the standard one
    /// (`layout::theme_style()`); the user's own themes keep the layout in use.  The layout's
    /// other choices (bar, sidebar side and width, entries) are kept, as Style does.
    pub fn pick_theme(&mut self, name: &str) {
        if let Some(style) = realhires::layout::theme_style(name) {
            if self.state.layout.style != style {
                self.set_style(style);
            }
        }
        self.set_theme(name);
    }
}

/// A theme's colours in `rect`: its background, the sidebar's strip, a panel and its accent.
fn tile(p: &egui::Painter, rect: Rect, t: &Theme, radius: egui::CornerRadius) {
    p.rect_filled(rect, radius, parse_hex(t.color("background")));
    let side = Rect::from_min_size(rect.min, vec2((rect.width() * 0.18).min(20.0), rect.height()));
    let side_radius = egui::CornerRadius { nw: radius.nw, sw: radius.sw, ne: 0, se: 0 };
    p.rect_filled(side, side_radius, parse_hex(t.color("sidebar")));
    let panel = Rect::from_min_size(pos2(side.right() + 6.0, rect.min.y + 8.0), vec2((rect.right() - side.right() - 12.0).max(0.0), 14.0));
    p.rect_filled(panel, 4, parse_hex(t.color("panel")));
    p.circle_filled(pos2(panel.right() - 7.0, panel.center().y), 4.0, parse_hex(t.color("accent")));
}

/// The theme's name at the bottom of its tile from `left`, in its own text colour.
fn label(ui: &Ui, rect: Rect, left: f32, name: &str, t: &Theme) {
    let width = rect.right() - left - 6.0;
    let text: Color32 = parse_hex(t.color("text"));
    let g = crate::pages::elided(ui, name, look::text(12.0), text, width);
    ui.painter().galley(pos2(left, rect.bottom() - 8.0 - g.size().y), g, text);
}
