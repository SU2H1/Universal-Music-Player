//! APK 1.1: choosing a phone's tabs (the user's ask of 2026-12-13, "make bottom tab
//! customizable", put in 1.1 on 2026-12-14 as the tab chooser).
//!
//! On a phone, Settings → Appearance → Layout has "Tabs at the foot": the tabs in their order,
//! each with its icon and name, ↑ and ↓ to move it and ✕ to take it off, then the other pages
//! that can be tabs (`layout::PHONE_TABS`), each with +, and Back to the Default (Home, Song Map,
//! EQ, Search) once they differ. A foot has five tabs at most, and Home, Library or More stays
//! among them (`layout::PHONE_TABS_ROOT`), so every page can still be reached. Each change is
//! kept in the layout at once (`layout::set_phone_tabs()`), and the foot follows it.

use egui::{vec2, Align, Layout, RichText, Sense, Ui};
use realhires::layout::{self, PHONE_TABS, PHONE_TABS_MOST, PHONE_TABS_ROOT};
use realhires::tr;

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::phone::phone_tab_icon;
use crate::player::Player;

/// The height of a tab's row.
const ROW: f32 = 48.0;
/// The size of the row's buttons.
const BUTTON: f32 = 36.0;

/// What a row's buttons asked for.
#[derive(Clone, Copy)]
enum Ask {
    Up,
    Down,
    Remove,
    Add,
}

/// One row: the tab's icon and name, then its buttons at the right (`buttons`: the icon, whether
/// it can be pressed, what it asks, its name for the tests). Returns what was pressed.
fn tab_row(ui: &mut Ui, pal: &Palette, key: &str, name: &str, buttons: &[(Icon, bool, Ask, &str)], hits: &mut Vec<(String, egui::Rect)>) -> Option<Ask> {
    let width = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
    ui.painter().hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0, pal.separator));
    let icon = egui::Rect::from_center_size(egui::pos2(r.left() + 16.0, r.center().y), vec2(24.0, 24.0));
    icons::paint(ui.painter(), icon, phone_tab_icon(key), pal.text);
    let room = width - 44.0 - buttons.len() as f32 * (BUTTON + 4.0);
    let name = crate::pages::elided(ui, name, look::text(16.0), pal.text, room.max(40.0));
    ui.painter().galley(egui::pos2(r.left() + 44.0, r.center().y - name.size().y / 2.0), name, pal.text);
    let mut asked = None;
    let mut right = egui::Rect::from_min_max(egui::pos2(r.right() - buttons.len() as f32 * (BUTTON + 4.0), r.top()), r.max);
    right = right.shrink2(vec2(0.0, (ROW - BUTTON) / 2.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(right).layout(Layout::left_to_right(Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (icon, enabled, ask, name) in buttons {
            let tip = match ask {
                Ask::Up => tr!("Move left"),
                Ask::Down => tr!("Move right"),
                Ask::Remove => tr!("Take off the foot"),
                Ask::Add => tr!("Add to the foot"),
            };
            let b = icons::button(ui, *icon, BUTTON, false, *enabled, tip);
            hits.push((format!("{name}:{key}"), b.rect));
            if b.clicked() {
                asked = Some(*ask);
            }
        }
    });
    asked
}

impl Player {
    /// Settings → Appearance → Layout on a phone: the tabs at the foot.
    pub(crate) fn phone_tabs_chooser(&mut self, ui: &mut Ui, pal: &Palette) {
        let tabs = self.state.layout.chosen_phone_tabs().clone();
        let default = layout::default_phone_tabs(&self.state.layout.style);
        let mut hits = vec![];
        let mut new: Option<Vec<String>> = None;
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("Tabs at the foot")).font(look::title(15.0)).color(pal.text));
        ui.add(
            egui::Label::new(
                RichText::new(tr!("Up to five, from left to right. Home, Library or More stays among them, so every page can be reached."))
                    .size(13.0)
                    .color(pal.secondary),
            )
            .wrap(),
        );
        // (the Mainstream layout's phone pages have their own tabs, `phonemain::MAIN_TABS`)
        // (nor has the Skin Head layout tabs at the foot, `phonethemes.rs`)
        let own = if self.main_phone() {
            Some(tr!("The Mainstream layout keeps its own tabs: Home, Search, My Library, EQ and Create. These are for the other layouts."))
        } else if self.state.layout.skinhead() {
            Some(tr!("The Skin Head layout has its bar at the top instead of tabs: Home, Library, EQ, Search and More. These are for the other layouts."))
        } else {
            None
        };
        if let Some(text) = own {
            ui.add(egui::Label::new(RichText::new(text).size(13.0).color(pal.accent)).wrap());
        }
        ui.add_space(4.0);
        let roots = tabs.iter().filter(|k| PHONE_TABS_ROOT.contains(&k.as_str())).count();
        ui.spacing_mut().item_spacing.y = 0.0;
        for (i, key) in tabs.iter().enumerate() {
            let removable = tabs.len() > 1 && (roots > 1 || !PHONE_TABS_ROOT.contains(&key.as_str()));
            let buttons = [
                (Icon::ChevronUp, i > 0, Ask::Up, "tabs_up"),
                (Icon::ChevronDown, i + 1 < tabs.len(), Ask::Down, "tabs_down"),
                (Icon::Close, removable, Ask::Remove, "tabs_remove"),
            ];
            let mut v = tabs.clone();
            match tab_row(ui, pal, key, &self.phone_tab_name(key), &buttons, &mut hits) {
                Some(Ask::Up) => v.swap(i, i - 1),
                Some(Ask::Down) => v.swap(i, i + 1),
                Some(Ask::Remove) => {
                    v.remove(i);
                }
                _ => continue,
            }
            new = Some(v);
        }
        // the pages that are not tabs
        let full = tabs.len() >= PHONE_TABS_MOST;
        ui.add_space(14.0);
        ui.label(RichText::new(tr!("Other pages")).size(13.0).color(pal.secondary));
        if full {
            ui.label(RichText::new(tr!("Five tabs at most: take one off the foot to add another.")).size(13.0).color(pal.secondary));
        }
        ui.add_space(2.0);
        for (key, _) in PHONE_TABS.iter().filter(|(k, _)| !tabs.iter().any(|t| t == k)) {
            if let Some(Ask::Add) = tab_row(ui, pal, key, &self.phone_tab_name(key), &[(Icon::Plus, !full, Ask::Add, "tabs_add")], &mut hits) {
                let mut v = tabs.clone();
                v.push(key.to_string());
                new = Some(v);
            }
        }
        ui.spacing_mut().item_spacing.y = 4.0;
        if tabs.iter().map(String::as_str).ne(default.iter().copied()) {
            ui.add_space(8.0);
            let b = crate::style::flat_button(ui, tr!("Back to the Default"), true);
            hits.push(("tabs_default".to_string(), b.rect));
            if b.clicked() {
                new = Some(default.iter().map(|k| k.to_string()).collect());
            }
        }
        self.phone.tab_rows = hits;
        if let Some(v) = new {
            self.set_layout(layout::set_phone_tabs(&self.state.layout, &v));
        }
    }
}
