//! 2.28 (the user's asks of 2026-12-10): each profile's stats, and the profile button.
//!
//! * **Each profile's stats**: with profiles on, Settings → Profiles shows every profile's
//!   plays and minutes under its name, and Stats… opens the Profile Stats window: its plays,
//!   minutes, liked songs and playlists, and Your Stats' cards over all its listening
//!   (`realhires::stats`, from its own plays, `Library::plays_of()`, and its own
//!   player.json, `profiles::state_of()`), worked out once per change of the play history.
//! * **The profile button** (`Player::profile_button()`): the picture of the profile in use
//!   (a person in a ring while profiles are off).  Its menu: Your Stats, Switch Profile…,
//!   Change Picture… and Manage Profiles (Use Profiles… while they are off).  The Mainstream
//!   layout has it at the top right, the Ethical layout at the top left of its sidebar, the
//!   Skin Head layout at the top right next to the search box (the user's screenshots of
//!   2026-12-10, layout ideas only); the standard layout reaches the same from Settings →
//!   Profiles and Your Stats.

use std::sync::Arc;

use egui::{vec2, Align2, CornerRadius, Rect, Response, RichText, Sense, Ui};
use realhires::i18n::tr_text;
use realhires::profiles;
use realhires::{n_, stats, tr};

use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{count, Page, Player};
use crate::phone::PhonePage;

/// What the stats of one profile show.
#[derive(Clone, Debug, Default)]
pub struct ProfileStats {
    pub stats: stats::Stats,
    pub liked: usize,
    pub playlists: usize,
}

impl Player {
    /// Profile `id`'s stats over all its listening, worked out again when the play history
    /// changes (the likes and playlists of the profile in use are always the current ones).
    pub fn profile_stats(&mut self, id: &str) -> Arc<ProfileStats> {
        let in_use = id == self.profile_in_use();
        let fresh = |s: &ProfileStats| (s.liked, s.playlists);
        if let Some((g, s)) = self.profiles.stats.get(id) {
            if *g == self.history_gen && (!in_use || fresh(s) == (self.state.liked.len(), self.state.playlists.len())) {
                return s.clone();
            }
        }
        let plays = self.history.as_ref().map(|h| h.plays_of(&profiles::plays_key(id), 0.0, None)).unwrap_or_default();
        let st = stats::compute(&plays, &stats::local_parts);
        let (liked, playlists) = if in_use {
            (self.state.liked.len(), self.state.playlists.len())
        } else {
            let state = profiles::state_of(id);
            (state.liked.len(), state.playlists.len())
        };
        let s = Arc::new(ProfileStats { stats: st, liked, playlists });
        self.profiles.stats.insert(id.to_string(), (self.history_gen, s.clone()));
        s
    }

    /// The line under a profile's name on Settings → Profiles: its plays and minutes.
    pub fn profile_summary(&mut self, id: &str) -> String {
        let s = self.profile_stats(id);
        if s.stats.logged == 0 {
            return tr!("Nothing played yet").to_string();
        }
        let minutes = (s.stats.seconds / 60.0).round() as usize;
        format!("{} · {}", count(s.stats.plays.max(0) as usize, n_!("1 play"), n_!("{n} plays")), count(minutes, n_!("1 minute"), n_!("{n} minutes")))
    }

    /// Open the Profile Stats window for profile `id`.
    pub fn open_profile_stats(&mut self, id: &str) {
        if self.profiles.list.get(id).is_some() {
            self.profiles.stats_win = Some(id.to_string());
        }
    }

    /// Settings → Profiles (its tab of the Settings page).
    pub fn open_profile_settings(&mut self) {
        self.settings_group = crate::pages::settings_tab_of(crate::pages::PROFILES_GROUP);
        self.go(Page::Settings);
    }

    /// The profile button: the picture of the profile in use; its menu has Your Stats and
    /// the profiles.  `size` is its width and height.
    pub fn profile_button(&mut self, ui: &mut Ui, pal: &Palette, size: f32) -> Response {
        let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
        let in_use = self.profile_in_use();
        let prof = self.profiles.list.enabled.then(|| self.profiles.list.get(&in_use).cloned()).flatten();
        let ring = resp.hovered().then_some(pal.secondary);
        match &prof {
            Some(p) => {
                let painter = ui.painter().clone();
                self.paint_profile(&painter, rect.center(), size / 2.0 - 3.0, p, ring);
            }
            None => {
                if resp.hovered() {
                    ui.painter().circle_filled(rect.center(), size / 2.0, pal.row_hover);
                }
                icons::paint(ui.painter(), rect.shrink(size * 0.12), Icon::Profile, pal.text);
            }
        }
        self.profiles.button = Some(rect);
        let tip = match &prof {
            Some(p) => p.name.clone(),
            None => tr!("Profile").to_string(),
        };
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
        egui::Popup::menu(&resp).show(|ui| self.profile_menu(ui, pal));
        resp
    }

    /// The profile button's menu.
    fn profile_menu(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut hits: Vec<(&'static str, Rect)> = vec![];
        let in_use = self.profile_in_use();
        let on = self.profiles.list.enabled;
        if let Some(p) = on.then(|| self.profiles.list.get(&in_use).cloned()).flatten() {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                let painter = ui.painter().clone();
                self.paint_profile(&painter, r.center(), 16.0, &p, None);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&p.name).strong().color(pal.text));
                    let summary = self.profile_summary(&in_use);
                    ui.label(RichText::new(summary).small().color(pal.secondary));
                });
            });
            ui.separator();
        }
        let r = ui.button(tr!("Your Stats"));
        hits.push(("stats", r.rect));
        if r.clicked() {
            self.go(Page::Stats);
            ui.close();
        }
        if on {
            let r = ui.button(tr!("Switch Profile…"));
            hits.push(("switch", r.rect));
            if r.clicked() {
                self.profiles.picker = true;
                ui.close();
            }
            let r = ui.button(tr!("Change Picture…"));
            hits.push(("picture", r.rect));
            if r.clicked() {
                self.open_profile_picture(&in_use);
                ui.close();
            }
            ui.separator();
            let r = ui.button(tr!("Manage Profiles"));
            hits.push(("manage", r.rect));
            if r.clicked() {
                self.open_profile_settings();
                ui.close();
            }
        } else {
            ui.separator();
            let r = ui.button(tr!("Use Profiles…"));
            hits.push(("manage", r.rect));
            if r.clicked() {
                self.open_profile_settings();
                ui.close();
            }
        }
        self.profiles.menu_hits = hits;
    }
}

/// One number of the Profile Stats window, in a tile.
fn tile(ui: &mut Ui, pal: &Palette, label: &str, big: &str, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 64.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), pal.lcd);
    ui.painter().text(rect.left_top() + vec2(12.0, 10.0), Align2::LEFT_TOP, label, look::text(12.0), pal.secondary);
    let g = crate::pages::elided(ui, big, look::title(20.0), pal.text, width - 24.0);
    ui.painter().galley(rect.left_top() + vec2(12.0, 30.0), g, pal.text);
}

/// The Profile Stats window; returns whether it is open.
pub fn stats_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    let Some(id) = p.profiles.stats_win.clone() else { return false };
    let Some(prof) = p.profiles.list.get(&id).cloned() else {
        p.profiles.stats_win = None;
        return false;
    };
    let s = p.profile_stats(&id);
    let own = p.profile_texture(&prof);
    let in_use = id == p.profile_in_use();
    let screen = ctx.content_rect();
    let mut open = true;
    let mut action: Option<&str> = None;
    let english = stats::cards(&s.stats);
    egui::Window::new(tr!("Profile Stats"))
        .id(egui::Id::new("profile-stats"))
        
        .collapsible(false)
        .resizable(false)
        .max_size(screen.size() - vec2(20.0, 40.0))
        .constrain_to(screen)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .phone_page(ctx, &mut open, tr!("Profile Stats"))
        .show(ctx, |ui| {
            let width = (screen.width() - 80.0).clamp(300.0, 560.0);
            ui.set_width(width);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                crate::profilepic::paint_avatar(ui.painter(), r.center(), 26.0, &prof, None, own.as_ref());
                ui.vertical(|ui| {
                    ui.label(RichText::new(&prof.name).font(look::title(20.0)).color(pal.text));
                    let note = match (in_use, s.stats.first) {
                        (_, Some(t)) => {
                            let d = stats::local_parts(t);
                            let day = tr_text(&stats::day_label(&format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)));
                            tr!("Listening since {date}", date = day)
                        }
                        (true, None) => tr!("In use").to_string(),
                        (false, None) => String::new(),
                    };
                    if !note.is_empty() {
                        ui.label(RichText::new(note).color(pal.secondary));
                    }
                });
            });
            ui.add_space(10.0);
            egui::ScrollArea::vertical().max_height((screen.height() - 260.0).max(160.0)).show(ui, |ui| {
                let gap = 8.0;
                let tw = (width - 3.0 * gap) / 4.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    let minutes = (s.stats.seconds / 60.0).round() as i64;
                    tile(ui, pal, tr!("Plays"), &stats::thousands(s.stats.plays), tw);
                    tile(ui, pal, tr!("Minutes listened"), &stats::thousands(minutes), tw);
                    tile(ui, pal, tr!("Liked Songs"), &stats::thousands(s.liked as i64), tw);
                    tile(ui, pal, tr!("Playlists"), &stats::thousands(s.playlists as i64), tw);
                });
                ui.add_space(12.0);
                if english.is_empty() {
                    ui.label(RichText::new(tr!("Nothing played yet")).color(pal.secondary));
                }
                egui::Grid::new("profile-stats-cards").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                    // the first card (minutes) is a tile already
                    for (label, big, detail) in english.iter().skip(1) {
                        let (l, b, d) = crate::library_pages::shown_card(label, big, detail);
                        ui.label(RichText::new(l).color(pal.secondary));
                        ui.vertical(|ui| {
                            ui.label(RichText::new(b).strong().color(pal.text));
                            if !d.is_empty() {
                                ui.label(RichText::new(d).small().color(pal.secondary));
                            }
                        });
                        ui.end_row();
                    }
                });
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if in_use {
                    if ui.button(tr!("Open Your Stats")).clicked() {
                        action = Some("open");
                    }
                } else if ui.button(tr!("Use This Profile")).clicked() {
                    action = Some("use");
                }
            });
        });
    let esc = p.name_dialog.is_none() && p.confirm.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape));
    match action {
        Some("open") => {
            p.profiles.stats_win = None;
            p.go(Page::Stats);
        }
        Some("use") => {
            p.profiles.stats_win = None;
            p.switch_profile(&id);
        }
        _ if !open || esc => p.profiles.stats_win = None,
        _ => {}
    }
    true
}
