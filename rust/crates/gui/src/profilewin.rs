//! 2.24 (issue #13 item 8): profiles in the app (`realhires::profiles` keeps them).
//!
//! Settings → Profiles turns them on and off, lists them with their pictures, and adds,
//! renames, deletes and switches; while they are on, "Who's Listening?" asks at every start
//! (`picker_window()`), and Switch Profile… on the same page opens it again.  2.58: the same page
//! with another computer's profiles, while its library is in use (`connected_picker()`).
//!
//! Choosing another profile starts the player again for it (`switched()`, called by the
//! window's `GuiApp` before the next frame): the player in use is closed as at the end of
//! the app (its state saved, the song stopped), the personal settings are swapped
//! (`Profiles::keep_settings()`, `settings_for()`), and a new `Player` is made, which reads
//! the chosen profile's player.json, plays, recaps and services.  So nothing of the other
//! profile can be left in a list or a cache.  The system's media controls and the Windows
//! taskbar buttons, which need the window, move to the new player.

use egui::{pos2, vec2, Align2, CornerRadius, FontId, Rect, RichText, Sense, Stroke, Ui};
use realhires::profiles::{self, NameProblem, Profiles, FIRST};
use realhires::tr;

use crate::look::{self, Palette};
use crate::player::{ConfirmAction, NameAction, Player};

pub const PICKER_ID: &str = "profiles-picker";

/// The app's side of the profiles.
pub struct ProfileUi {
    /// what profiles.json holds, saved after every change
    pub list: Profiles,
    /// the profile chosen, made the one in use before the next frame (`switched()`)
    pub switch_to: Option<String>,
    /// Who's Listening? is open
    pub picker: bool,
    /// each tile of Who's Listening? as drawn last: (profile id, or "" for Add Profile, where)
    pub tiles: Vec<(String, Rect)>,
    /// 2.28: the profiles' own pictures as textures (None: none), read once per change
    pub pictures: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    /// 2.28: the Profile Picture window
    pub picture_win: Option<crate::profilepic::PictureWin>,
    /// 2.28: the profile whose Profile Stats window is open
    pub stats_win: Option<String>,
    /// 2.28: each profile's stats, with the play history's generation they were worked out for
    pub stats: std::collections::HashMap<String, (u64, std::sync::Arc<crate::profilestats::ProfileStats>)>,
    /// 2.28: where the profile button was drawn last (None in the standard layout)
    pub button: Option<Rect>,
    /// 2.28: where the profile button's menu entries were drawn last (tests): "stats",
    /// "switch", "picture", "manage"
    pub menu_hits: Vec<(&'static str, Rect)>,
    /// 2.28: where each profile's Picture… and Stats… were drawn on Settings → Profiles
    /// (tests): ("picture:<id>" or "stats:<id>", where)
    pub settings_hits: Vec<(String, Rect)>,
}

impl ProfileUi {
    /// The profiles read at the start; Who's Listening? opens when they are on.
    pub fn new(list: Profiles) -> ProfileUi {
        let picker = list.enabled;
        ProfileUi {
            list,
            switch_to: None,
            picker,
            tiles: vec![],
            pictures: Default::default(),
            picture_win: None,
            stats_win: None,
            stats: Default::default(),
            button: None,
            menu_hits: vec![],
            settings_hits: vec![],
        }
    }
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// A name problem in words.
pub(crate) fn problem_text(p: NameProblem) -> String {
    match p {
        NameProblem::Empty => tr!("Give the profile a name.").to_string(),
        NameProblem::Taken(name) => tr!("There is already a profile called “{name}”.", name = name),
        NameProblem::TooMany => tr!("This computer has as many profiles as it can have ({n}).", n = profiles::MAX_PROFILES),
    }
}

impl Player {
    pub(crate) fn save_profiles(&mut self) {
        if let Err(e) = self.profiles.list.save(None) {
            realhires::applog::warning("Profiles", &format!("The profiles could not be saved: {e}"));
            self.scanner.info = Some((tr!("Profiles").into(), tr!("The profiles could not be saved: {e}.", e = e)));
        }
    }

    /// The profile in use.
    pub fn profile_in_use(&self) -> String {
        profiles::active()
    }

    /// Turn profiles on (the data there is becomes the first profile) or off (the first
    /// profile is used again; the others are kept).
    pub fn set_profiles_on(&mut self, on: bool) {
        if on == self.profiles.list.enabled {
            return;
        }
        self.profiles.list.set_enabled(on, &profiles::default_name(), now());
        self.save_profiles();
        realhires::applog::info("Profiles", if on { "Profiles were turned on." } else { "Profiles were turned off." });
        if !on && self.profile_in_use() != FIRST {
            self.switch_profile(FIRST);
        }
    }

    /// Add Profile…: a new profile with this computer's library and nothing else of its own.
    pub fn add_profile(&mut self, name: &str) -> Result<String, String> {
        let cfg = self.scanner.cfg.clone();
        let id = self.profiles.list.add(name, &cfg, now()).map_err(problem_text)?;
        self.save_profiles();
        realhires::applog::info("Profiles", "A profile was added.");
        Ok(id)
    }

    pub fn rename_profile(&mut self, id: &str, name: &str) -> Result<(), String> {
        self.profiles.list.rename(id, name).map_err(problem_text)?;
        self.save_profiles();
        Ok(())
    }

    /// Delete a profile (asked first): its likes, playlists, play history, recaps,
    /// services and settings; never the first profile or the one in use.
    pub fn delete_profile(&mut self, id: &str) {
        if id == FIRST || id == self.profile_in_use() || !self.profiles.list.remove(id) {
            return;
        }
        self.save_profiles();
        match profiles::delete_files(id, self.history.as_ref()) {
            Ok(plays) => {
                realhires::applog::info("Profiles", &format!("A profile was deleted, with {plays} plays."));
            }
            Err(e) => {
                realhires::applog::warning("Profiles", &format!("A deleted profile's folder could not be removed: {e}"));
            }
        }
    }

    /// A job that writes songs is under way (renaming, deleting, converting, writing
    /// ReplayGain tags, ripping or burning a CD): another profile waits for it, as closing its
    /// window does.
    fn writing_files(&self) -> bool {
        self.tag_job.is_some()
            || self.delete_job.is_some()
            || self.convert_win.as_ref().is_some_and(|w| w.busy())
            || self.rip_win.as_ref().is_some_and(|w| w.busy())
            || self.burn_win.as_ref().is_some_and(|w| w.busy())
            || self.rg_scan.as_ref().is_some_and(|w| w.busy())
    }

    /// Use profile `id` from the next frame on (the app starts again for it).
    pub fn switch_profile(&mut self, id: &str) {
        self.profiles.picker = false;
        if id == self.profile_in_use() || (id != FIRST && self.profiles.list.get(id).is_none()) {
            return;
        }
        if self.writing_files() {
            self.scanner.info = Some((
                tr!("Profiles").into(),
                tr!("Songs are being written. Switch profiles when that is done.").into(),
            ));
            return;
        }
        self.profiles.switch_to = Some(id.to_string());
    }

    /// Settings → Profiles.
    pub fn profiles_settings(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.label(
            RichText::new(tr!(
                "Profiles let everyone who uses this computer keep their own likes and dislikes, playlists, play \
                 history and Your Stats, For You, yearly recaps, layout, equalizer, listening services, theme and \
                 language, over the same library. The songs, their Quality Check results, moods and loudness, and the \
                 other settings are shared."
            ))
            .color(pal.secondary),
        );
        ui.add_space(10.0);
        let mut on = self.profiles.list.enabled;
        if ui.checkbox(&mut on, tr!("Use profiles")).changed() {
            self.set_profiles_on(on);
        }
        ui.add_space(4.0);
        if !self.profiles.list.enabled {
            let name = self.profiles.list.profiles.first().map(|p| p.name.clone()).unwrap_or_default();
            let text = match self.profiles.list.profiles.len() {
                0 => tr!("Turned on, the likes, playlists and history you have now become your profile, and Who's Listening? asks at every start.").to_string(),
                1 => tr!("Profiles are off: the app uses the likes, playlists and history of {name}.", name = name),
                2 => tr!(
                    "Profiles are off: the app uses the likes, playlists and history of {name}. The other profile is kept until you delete it.",
                    name = name
                ),
                n => tr!(
                    "Profiles are off: the app uses the likes, playlists and history of {name}. The other {n} profiles are kept until you delete them.",
                    name = name,
                    n = n - 1
                ),
            };
            ui.label(RichText::new(text).color(pal.secondary));
            return;
        }
        ui.label(RichText::new(tr!("Who's Listening? asks at every start.")).color(pal.secondary));
        ui.add_space(10.0);
        let in_use = self.profile_in_use();
        let list = self.profiles.list.profiles.clone();
        // 2.28: each profile's picture and plays (worked out once per change of the history)
        let shown: Vec<(Option<egui::TextureHandle>, String)> =
            list.iter().map(|p| (self.profile_texture(p), self.profile_summary(&p.id))).collect();
        let mut action: Option<(&str, String)> = None;
        let mut hits: Vec<(String, Rect)> = vec![];
        egui::Grid::new("profiles-list").num_columns(3).spacing([12.0, 10.0]).show(ui, |ui| {
            for (p, (own, summary)) in list.iter().zip(&shown) {
                let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                crate::profilepic::paint_avatar(ui.painter(), rect.center(), 16.0, p, None, own.as_ref());
                if resp.on_hover_text(tr!("Change Picture…")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    action = Some(("picture", p.id.clone()));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new(&p.name).strong().color(pal.text));
                    let note = match (p.id == in_use, p.is_first()) {
                        (true, true) => tr!("In use · the first profile").to_string(),
                        (true, false) => tr!("In use").to_string(),
                        (false, true) => tr!("The first profile").to_string(),
                        (false, false) => String::new(),
                    };
                    if !note.is_empty() {
                        ui.label(RichText::new(note).small().color(pal.secondary));
                    }
                    ui.label(RichText::new(summary).small().color(pal.secondary));
                });
                ui.horizontal_wrapped(|ui| {
                    if p.id != in_use && ui.button(tr!("Use")).clicked() {
                        action = Some(("use", p.id.clone()));
                    }
                    let r = ui.button(tr!("Stats…"));
                    hits.push((format!("stats:{}", p.id), r.rect));
                    if r.clicked() {
                        action = Some(("stats", p.id.clone()));
                    }
                    let r = ui.button(tr!("Picture…"));
                    hits.push((format!("picture:{}", p.id), r.rect));
                    if r.clicked() {
                        action = Some(("picture", p.id.clone()));
                    }
                    if ui.button(tr!("Rename…")).clicked() {
                        action = Some(("rename", p.id.clone()));
                    }
                    let can_delete = !p.is_first() && p.id != in_use;
                    let r = ui.add_enabled(can_delete, egui::Button::new(tr!("Delete…")));
                    let r = if p.is_first() {
                        r.on_disabled_hover_text(tr!("The first profile keeps the data there was before profiles; it cannot be deleted."))
                    } else {
                        r.on_disabled_hover_text(tr!("Switch to another profile to delete this one."))
                    };
                    if r.clicked() {
                        action = Some(("delete", p.id.clone()));
                    }
                });
                ui.end_row();
            }
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let room = self.profiles.list.profiles.len() < profiles::MAX_PROFILES;
            if ui.add_enabled(room, egui::Button::new(tr!("Add Profile…"))).clicked() {
                action = Some(("add", String::new()));
            }
            if ui.button(tr!("Switch Profile…")).clicked() {
                self.profiles.picker = true;
            }
        });
        self.profiles.settings_hits = hits;
        match action {
            Some(("use", id)) => self.switch_profile(&id),
            Some(("stats", id)) => self.open_profile_stats(&id),
            Some(("picture", id)) => self.open_profile_picture(&id),
            Some(("rename", id)) => {
                let name = self.profiles.list.get(&id).map(|p| p.name.clone()).unwrap_or_default();
                self.ask_name(tr!("Rename Profile"), &name, NameAction::RenameProfile(id));
            }
            Some(("delete", id)) => self.confirm = Some(ConfirmAction::DeleteProfile(id)),
            Some(("add", _)) => self.ask_name(tr!("Add Profile"), "", NameAction::NewProfile),
            _ => {}
        }
    }
}

/// What was tapped on Who's Listening?.
#[derive(Default)]
struct PickerTaps {
    chosen: Option<String>,
    add: bool,
    manage: bool,
    tiles: Vec<(String, Rect)>,
}

/// Who's Listening?'s tiles, `per_row` in a row: each profile's picture (`radius` across) and
/// name, then Add Profile while there is room for one more.
#[allow(clippy::too_many_arguments)]
fn picker_tiles(ui: &mut Ui, pal: &Palette, list: &[profiles::Profile], own: &[Option<egui::TextureHandle>], in_use: &str, room: bool, per_row: usize, tile: egui::Vec2, radius: f32, t: &mut PickerTaps) {
    let count = list.len() + usize::from(room);
    for row in 0..count.div_ceil(per_row) {
        ui.horizontal(|ui| {
            for i in row * per_row..((row + 1) * per_row).min(count) {
                let (rect, resp) = ui.allocate_exact_size(tile, Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(10), pal.row_hover);
                }
                let center = pos2(rect.center().x, rect.top() + 12.0 + radius);
                let label_at = pos2(rect.center().x, center.y + radius + 18.0);
                match list.get(i) {
                    Some(prof) => {
                        let ring = (prof.id == in_use).then_some(pal.accent);
                        crate::profilepic::paint_avatar(ui.painter(), center, radius, prof, ring, own[i].as_ref());
                        let name = crate::pages::elided(ui, &prof.name, look::text(14.0 * radius / 40.0), pal.text, rect.width() - 8.0);
                        ui.painter().galley(label_at - name.size() / 2.0, name, pal.text);
                        if resp.clicked() {
                            t.chosen = Some(prof.id.clone());
                        }
                        t.tiles.push((prof.id.clone(), rect));
                    }
                    None => {
                        ui.painter().circle_stroke(center, radius, Stroke::new(2.0, pal.secondary));
                        ui.painter().text(center, Align2::CENTER_CENTER, "+", FontId::proportional(radius), pal.secondary);
                        let name = crate::pages::elided(ui, tr!("Add Profile"), look::text(14.0 * radius / 40.0), pal.secondary, rect.width() - 8.0);
                        ui.painter().galley(label_at - name.size() / 2.0, name, pal.secondary);
                        if resp.clicked() {
                            t.add = true;
                        }
                        t.tiles.push((String::new(), rect));
                    }
                }
            }
        });
    }
}

/// The page of profiles to choose from: on a phone a page of its own over the whole screen (the
/// user's ask of 2026-12-14, issue #96: it popped up as a sheet at the start), with two big
/// pictures in a row, else a window.  `room`: Add Profile is there; `manage`: Manage Profiles;
/// `keys`: nothing is open over it.  Whether it stays open, and what was tapped.
struct Picker<'a> {
    title: &'a str,
    list: &'a [profiles::Profile],
    own: &'a [Option<egui::TextureHandle>],
    in_use: &'a str,
    room: bool,
    manage: bool,
    keys: bool,
}

fn picker_page(p: &mut Player, ctx: &egui::Context, pal: &Palette, what: Picker) -> (bool, PickerTaps) {
    let Picker { title, list, own, in_use, room, manage, keys } = what;
    let screen = ctx.content_rect();
    let mut open = true;
    let mut t = PickerTaps::default();
    if crate::phone::is_phone(ctx) {
        let page = crate::phone::full_page(ctx, pal, "profiles", title, !keys, |ui| {
            ui.add_space(12.0);
            let width = ui.available_width();
            let per_row = if width > 470.0 { 3 } else { 2 };
            let tile = vec2(((width - 8.0 * per_row as f32) / per_row as f32).min(180.0), 190.0);
            let used = (tile.x + ui.spacing().item_spacing.x) * per_row.min(list.len() + usize::from(room)) as f32;
            ui.horizontal(|ui| {
                ui.add_space(((width - used) / 2.0).max(0.0));
                ui.vertical(|ui| picker_tiles(ui, pal, list, own, in_use, room, per_row, tile, 56.0, &mut t));
            });
            ui.add_space(16.0);
            ui.vertical_centered(|ui| {
                if manage && ui.add(egui::Button::new(RichText::new(tr!("Manage Profiles")).size(15.0)).frame(false).min_size(vec2(0.0, 44.0))).clicked() {
                    t.manage = true;
                }
            });
        });
        p.phone.page_hits = vec![("back", page.back_rect), ("title", page.title_rect)];
        open = !page.back;
    } else {
        egui::Window::new(title)
            .id(egui::Id::new(PICKER_ID))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .max_size(screen.size() - vec2(20.0, 40.0))
            .constrain_to(screen)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(screen.center())
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(screen.height() - 160.0).show(ui, |ui| {
                    let per_row = (((screen.width() - 80.0) / 124.0).floor() as usize).clamp(2, 5);
                    let count = list.len() + usize::from(room);
                    ui.set_width(per_row.min(count) as f32 * 124.0);
                    picker_tiles(ui, pal, list, own, in_use, room, per_row, vec2(116.0, 132.0), 40.0, &mut t);
                });
                if manage {
                    ui.add_space(8.0);
                    ui.vertical_centered(|ui| {
                        if ui.link(tr!("Manage Profiles")).clicked() {
                            t.manage = true;
                        }
                    });
                }
            });
    }
    if keys && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        open = false;
    }
    (open, t)
}

/// 2.58: Who's Listening? with the profiles of the computer whose library is in use: the one
/// chosen gets this device's likes, playlists, moods and plays there.  Returns whether it is open.
pub fn connected_picker(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    let room = p.can_add_connected_profile();
    let Some(c) = p.connlib.connected.as_ref().filter(|c| p.connlib.picker && (room || !c.profiles.is_empty())) else {
        p.connlib.picker = false;
        return false;
    };
    let (list, in_use) = (c.profiles.clone(), c.profile.clone());
    let title = tr!("Who's Listening on {name}?", name = realhires::netshare::short_name(&c.name)).to_string();
    let own = vec![None; list.len()];
    let keys = p.name_dialog.is_none() && p.confirm.is_none();
    let what = Picker { title: &title, list: &list, own: &own, in_use: &in_use, room, manage: false, keys };
    let (open, t) = picker_page(p, ctx, pal, what);
    p.connlib.tiles = t.tiles;
    if t.add {
        p.ask_name(tr!("Add Profile"), "", NameAction::NewConnectedProfile);
    } else if let Some(id) = t.chosen {
        p.choose_connected_profile(&id);
    } else if !open {
        p.keep_connected_profile();
    }
    true
}

/// Who's Listening?: the profiles to choose from, and Add Profile.  Returns whether it is open.
pub fn picker_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) -> bool {
    if !p.profiles.picker || !p.profiles.list.enabled {
        p.profiles.picker = false;
        return false;
    }
    let keys = p.name_dialog.is_none() && p.confirm.is_none();
    let in_use = p.profile_in_use();
    let list = p.profiles.list.profiles.clone();
    let own: Vec<Option<egui::TextureHandle>> = list.iter().map(|q| p.profile_texture(q)).collect();
    let room = list.len() < profiles::MAX_PROFILES;
    let what = Picker { title: tr!("Who's Listening?"), list: &list, own: &own, in_use: &in_use, room, manage: true, keys };
    let (open, t) = picker_page(p, ctx, pal, what);
    let PickerTaps { chosen, add, manage, tiles } = t;
    p.profiles.tiles = tiles;
    if let Some(id) = chosen {
        p.switch_profile(&id);
        return true;
    }
    if add {
        p.ask_name(tr!("Add Profile"), "", NameAction::NewProfile);
    }
    if manage {
        p.profiles.picker = false;
        p.settings_group = crate::pages::settings_tab_of(crate::pages::PROFILES_GROUP);
        p.go(crate::player::Page::Settings);
        return true;
    }
    if !open {
        p.profiles.picker = false; // the profile in use goes on
    }
    true
}

/// The player for the profile chosen in `old` (`ProfileUi::switch_to`), made after `old`
/// was closed as at the end of the app; `old` itself when none was chosen.
pub fn switched(mut old: Player, ctx: &egui::Context) -> Player {
    let Some(to) = old.profiles.switch_to.take() else { return old };
    let from = profiles::active();
    old.on_exit();
    // the settings in use, a change still waiting on the Settings page included
    let cfg = old.settings_draft_ref().cloned().unwrap_or_else(|| old.scanner.cfg.clone());
    let mut list = old.profiles.list.clone();
    list.keep_settings(&from, &cfg);
    if list.enabled {
        list.last = to.clone();
    }
    let to = list.in_use().to_string();
    let cfg = list.settings_for(&to, &cfg);
    if let Err(e) = list.save(None) {
        realhires::applog::warning("Profiles", &format!("The profiles could not be saved: {e}"));
    }
    if let Err(e) = realhires::settings::save(&cfg, None) {
        realhires::applog::warning("Profiles", &format!("The settings could not be saved: {e}"));
    }
    realhires::applog::info("Profiles", "Another profile is in use.");
    let taskbar = std::mem::take(&mut old.taskbar);
    let logo = std::mem::take(&mut old.logo); // 2.41
    let media = std::mem::take(&mut old.media);
    let mini = std::mem::take(&mut old.mini); // 2.41: the mini player stays open
    // the song, the servers and the plugins of the player in use end before the new one starts
    drop(old);
    ctx.set_zoom_factor(1.0); // the new player sets its own text size
    let mut p = Player::new(ctx, cfg, vec![]);
    p.taskbar = taskbar;
    p.logo = logo;
    p.media = media;
    p.mini = mini;
    p.profiles.picker = false;
    ctx.request_repaint();
    p
}
