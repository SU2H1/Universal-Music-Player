//! Settings → Appearance → Customize (2.20, issue #13 item 17, "Easy customisation"): the
//! main colours and the panels' places in one place, under the Font and Text size settings
//! (`text_size`, applied as egui's zoom so the controls grow with the text).
//!
//! * The colours of the sidebar, the page, the playback bar, the accent and the text, each
//!   with an RGB colour picker.  A change goes into the user's own theme in use; while a
//!   built-in theme, a theme file or "Match the system" is in use, a copy of it named
//!   "My colours" (or "My colours 2", …) is made, chosen and changed, so the themes, their
//!   files and their deeper colours (Themes below) stay as they are.
//! * The sidebar on the left or the right, the playback bar at the top or the bottom, the
//!   sidebar's width and Now Playing's cover on the left or the right: the same values as the
//!   Layout section's menus, kept in the layout (player.json).

use egui::{RichText, Ui};
use realhires::json::Value;
use realhires::layout;
use realhires::themes::{self, Theme};
use realhires::{i18n, tr};

use crate::look::{self, Palette};
use crate::player::Player;

/// The name of the theme the Customize section makes from a theme that cannot be changed.
pub const MY_COLOURS: &str = "My colours";

/// The colours the section offers (keys of `themes::COLOR_KEYS`).
pub const COLOURS: [&str; 5] = ["sidebar", "background", "panel", "accent", "text"];

fn colour_label(key: &str) -> String {
    match key {
        "sidebar" => tr!("Sidebar"),
        "background" => tr!("Page"),
        "panel" => tr!("Playback bar"),
        "accent" => tr!("Accent"),
        _ => tr!("Text"),
    }
    .to_string()
}

/// The text size kept within its limits (80–130 %).
pub fn clean_text_size(size: i64) -> i64 {
    size.clamp(80, 130)
}

/// "My colours", or "My colours 2", … when that name is taken.
pub fn my_colours_name(all: &[Theme]) -> String {
    let taken: Vec<String> = themes::names(all).iter().map(|n| n.to_lowercase()).collect();
    let mut name = MY_COLOURS.to_string();
    let mut n = 2;
    while taken.contains(&name.to_lowercase()) {
        name = format!("{MY_COLOURS} {n}");
        n += 1;
    }
    name
}

impl Player {
    /// The theme chosen on the Settings page (its draft) or in use.
    fn chosen_theme(&self) -> String {
        self.settings_draft_ref().map_or_else(|| self.scanner.cfg.theme.clone(), |d| d.theme.clone())
    }

    /// Change one of the theme's colours (`key` of `themes::COLOR_KEYS`, `hex` "#rrggbb"):
    /// the user's own theme in use is changed, any other is copied into "My colours" first,
    /// which is then used.  Returns the name of the theme changed.
    pub fn customize_color(&mut self, key: &str, hex: &str) -> Option<String> {
        let k = themes::COLOR_KEYS.iter().position(|c| *c == key)?;
        let chosen = self.chosen_theme();
        if let Some(t) = self.custom_themes.iter_mut().find(|t| t.name == chosen) {
            if t.colors[k] != hex {
                t.colors[k] = hex.to_string();
                self.themes_changed();
            }
            return Some(chosen);
        }
        let all = self.all_themes();
        let mut t = themes::resolve(&chosen, self.ctx.global_style().visuals.dark_mode, &all);
        t.name = my_colours_name(&all);
        t.colors[k] = hex.to_string();
        let name = t.name.clone();
        self.custom_themes.push(t);
        self.themes_changed();
        self.set_theme(&name);
        Some(name)
    }

    /// Settings → Appearance → Customize.
    pub(crate) fn customize_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("Customize")).font(look::title(15.0)).color(pal.text));
        ui.add_space(2.0);
        ui.label(
            RichText::new(tr!(
                "The main colours and where the panels are; the font and the text size are above. A colour changed here changes your own theme in use, or makes one from the theme in use, called “My colours”; the panels' places are kept in the layout."
            ))
            .color(pal.secondary),
        );
        ui.add_space(6.0);
        let chosen = self.chosen_theme();
        let current = themes::resolve(&chosen, ui.ctx().global_style().visuals.dark_mode, &self.all_themes());
        let mut changed = None;
        egui::Grid::new("customize-colours").num_columns(6).spacing([10.0, 8.0]).show(ui, |ui| {
            for (i, key) in COLOURS.iter().enumerate() {
                let k = themes::COLOR_KEYS.iter().position(|c| c == key).unwrap_or(0);
                ui.label(colour_label(key));
                let mut c = look::parse_hex(&current.colors[k]);
                if egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque).changed() {
                    changed = Some((*key, look::to_hex(c)));
                }
                if i % 3 == 2 {
                    ui.end_row();
                }
            }
        });
        if let Some((key, hex)) = changed {
            self.customize_color(key, &hex);
        }
        ui.add_space(8.0);
        let lay = self.state.layout.clone();
        let mut set: Option<(&str, Value)> = None;
        egui::Grid::new("customize-panels").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            for (name, label, choices, now) in [
                ("sidebar_side", tr!("Sidebar"), &layout::SIDE_LABELS, &lay.sidebar_side),
                ("bar", tr!("Playback bar"), &layout::BAR_LABELS, &lay.bar),
                ("cover", tr!("Now Playing cover"), &layout::COVER_LABELS, &lay.cover),
            ] {
                ui.label(RichText::new(label).color(pal.secondary));
                ui.horizontal(|ui| {
                    for (v, shown) in choices.iter() {
                        if ui.radio(now.as_str() == *v, i18n::tr(shown)).clicked() && now.as_str() != *v {
                            set = Some((name, Value::Str(v.to_string())));
                        }
                    }
                });
                ui.end_row();
            }
            ui.label(RichText::new(tr!("Sidebar width")).color(pal.secondary));
            // the width is kept (and the sidebar follows) when the slider is let go
            let id = ui.id().with("customize-width");
            let mut w = ui.data(|d| d.get_temp::<i64>(id)).unwrap_or(lay.sidebar_width);
            let r = ui.add(egui::Slider::new(&mut w, layout::SIDEBAR_MIN_WIDTH..=layout::SIDEBAR_MAX_WIDTH).suffix(" px"));
            if r.dragged() {
                ui.data_mut(|d| d.insert_temp(id, w));
            } else {
                ui.data_mut(|d| d.remove::<i64>(id));
            }
            if (r.changed() && !r.dragged()) || r.drag_stopped() {
                set = Some(("sidebar_width", Value::Int(w)));
            }
            ui.end_row();
        });
        if let Some((name, v)) = set {
            self.change_layout(name, v);
        }
    }
}
