//! 2.24 (issue #13 item 8): profiles in the app (`realhires::profiles` keeps them).
//!
//! Settings → Profiles turns them on and off, lists them with their pictures, and adds,
//! renames, deletes and switches; while they are on, "Who's Listening?" asks at every start
//! (`picker_window()`), and Switch Profile… on the same page opens it again.  2.58: the same page
//! with another computer's profiles, while its library is in use (`connected_picker()`).  2.64: it
//! fills the whole window on the desktop too (`whole_window()`), as it did on the phone.
//!
//! Choosing another profile starts the player again for it (`switched()`, called by the
//! window's `GuiApp` before the next frame): the player in use is closed as at the end of
//! the app (its state saved, the song stopped), the personal settings are swapped
//! (`Profiles::keep_settings()`, `settings_for()`), and a new `Player` is made, which reads
//! the chosen profile's player.json, plays, recaps and services.  So nothing of the other
//! profile can be left in a list or a cache.  The system's media controls and the Windows
//! taskbar buttons, which need the window, move to the new player.

use egui::{pos2, vec2, CornerRadius, Rect, RichText, Sense, Stroke, Ui};
use realhires::profiles::{self, NameProblem, Profiles, FIRST};
use realhires::tr;

use crate::look::{self, Palette};
use crate::player::{ConfirmAction, NameAction, Player};

const PICKER_ID: &str = "profiles-picker";
/// 2.64: how large the pictures of Who's Listening? are drawn in the desktop's window at least
/// and at most (their radius), and how many stand in a row at most.
const PICKER_RADIUS: std::ops::RangeInclusive<f32> = 40.0..=140.0;
const PICKER_ROW: usize = 6;
/// Settings → Profiles: the room of a profile's picture, what stands between its columns, and
/// the room its buttons take in one line.
const PROFILE_CELL: f32 = 36.0;
const PROFILE_GAP: f32 = 12.0;
const PROFILE_BUTTONS: f32 = 360.0;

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
    /// 2.64: where the X of Who's Listening? was drawn last (None on a phone, which has Back)
    pub picker_close: Option<Rect>,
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
            picker_close: None,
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
        // what stands beside each picture: the profile's name, what it is, its plays
        let texts: Vec<Vec<RichText>> = list
            .iter()
            .zip(&shown)
            .map(|(p, (_, summary))| {
                let note = match (p.id == in_use, p.is_first()) {
                    (true, true) => tr!("In use · the first profile"),
                    (true, false) => tr!("In use"),
                    (false, true) => tr!("The first profile"),
                    (false, false) => "",
                };
                let mut lines = vec![RichText::new(&p.name).strong().color(pal.text)];
                lines.extend([note, summary].into_iter().filter(|t| !t.is_empty()).map(|t| RichText::new(t).small().color(pal.secondary)));
                lines
            })
            .collect();
        // 2.64.1: as wide as the longest of them.  A grid's column (all but its last) is only as
        // wide as it was in the frame before, so texts that may wrap stayed in its narrowest
        // cell.  In a narrow window the buttons keep half of the room, and the texts wrap.
        let room = (ui.available_width() - PROFILE_CELL - 2.0 * PROFILE_GAP).max(0.0);
        let widest = texts
            .iter()
            .flatten()
            .map(|t| egui::WidgetText::from(t.clone()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body).size().x)
            .fold(0.0, f32::max);
        let text_width = widest.ceil().min(room - PROFILE_BUTTONS.min(room / 2.0));
        let mut action: Option<(&str, String)> = None;
        let mut hits: Vec<(String, Rect)> = vec![];
        egui::Grid::new("profiles-list").num_columns(3).spacing([PROFILE_GAP, 10.0]).show(ui, |ui| {
            for ((p, (own, _)), lines) in list.iter().zip(&shown).zip(texts) {
                let (rect, resp) = ui.allocate_exact_size(vec2(PROFILE_CELL, PROFILE_CELL), Sense::click());
                crate::profilepic::paint_avatar(ui.painter(), rect.center(), 16.0, p, None, own.as_ref());
                if resp.on_hover_text(tr!("Change Picture…")).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    action = Some(("picture", p.id.clone()));
                }
                ui.vertical(|ui| {
                    ui.set_width(text_width);
                    for line in lines {
                        ui.label(line);
                    }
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

/// How Who's Listening?'s tiles are laid out: `per_row` in a row, each `size` with a picture of
/// `radius`; `centred`: every row in the middle of the page (else from the left).
struct Tiles {
    per_row: usize,
    size: egui::Vec2,
    radius: f32,
    centred: bool,
}

impl Tiles {
    /// From a picture's middle to its name's.
    fn to_name(radius: f32) -> f32 {
        radius + (radius * 0.32).max(18.0)
    }

    /// 2.64: the desktop's: the pictures as large as `room` allows for `count` of them, in rows
    /// that differ by one tile at most; `gap` is what stands between two tiles.
    fn filling(room: egui::Vec2, count: usize, gap: egui::Vec2) -> Tiles {
        let count = count.max(1);
        let (least, most) = (*PICKER_RADIUS.start(), *PICKER_RADIUS.end());
        let mut radius = (room.min_elem() * 0.2).clamp(least, most).round();
        loop {
            let size = vec2(2.0 * radius + 36.0, 12.0 + radius + Tiles::to_name(radius) + 22.0);
            let fit = (((room.x + gap.x) / (size.x + gap.x)).floor() as usize).clamp(1, PICKER_ROW);
            let rows = count.div_ceil(fit);
            if radius <= least || rows as f32 * (size.y + gap.y) - gap.y <= room.y {
                return Tiles { per_row: count.div_ceil(rows), size, radius, centred: true };
            }
            radius = (radius - 4.0).max(least);
        }
    }

    fn height(&self, count: usize, gap: f32) -> f32 {
        count.div_ceil(self.per_row) as f32 * (self.size.y + gap) - gap
    }
}

/// Who's Listening?'s tiles: each profile's picture and name, then Add Profile while there is
/// room for one more.
fn picker_tiles(ui: &mut Ui, pal: &Palette, what: &Picker, tiles: &Tiles, t: &mut PickerTaps) {
    let Picker { list, own, in_use, room, .. } = what;
    let Tiles { per_row, size, radius, centred } = *tiles;
    let count = list.len() + usize::from(*room);
    let font = || look::text((14.0 * radius / 40.0).min(20.0));
    let width = ui.available_width();
    for row in 0..count.div_ceil(per_row) {
        ui.horizontal(|ui| {
            let these = row * per_row..((row + 1) * per_row).min(count);
            if centred {
                let used = these.len() as f32 * (size.x + ui.spacing().item_spacing.x) - ui.spacing().item_spacing.x;
                ui.add_space(((width - used) / 2.0).max(0.0));
            }
            for i in these {
                let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(10), pal.row_hover);
                }
                let center = pos2(rect.center().x, rect.top() + 12.0 + radius);
                let label_at = pos2(rect.center().x, center.y + Tiles::to_name(radius));
                match list.get(i) {
                    Some(prof) => {
                        let ring = (prof.id == *in_use).then_some(pal.accent);
                        crate::profilepic::paint_avatar(ui.painter(), center, radius, prof, ring, own[i].as_ref());
                        let name = crate::pages::elided(ui, &prof.name, font(), pal.text, rect.width() - 8.0);
                        ui.painter().galley(label_at - name.size() / 2.0, name, pal.text);
                        if resp.clicked() {
                            t.chosen = Some(prof.id.clone());
                        }
                        t.tiles.push((prof.id.clone(), rect));
                    }
                    None => {
                        ui.painter().circle_stroke(center, radius, Stroke::new(2.0, pal.secondary));
                        // (two lines: a font's + stands under the middle, which shows at this size)
                        let (arm, line) = (radius * 0.26, Stroke::new((radius * 0.07).max(2.0), pal.secondary));
                        ui.painter().line_segment([center - vec2(arm, 0.0), center + vec2(arm, 0.0)], line);
                        ui.painter().line_segment([center - vec2(0.0, arm), center + vec2(0.0, arm)], line);
                        let name = crate::pages::elided(ui, tr!("Add Profile"), font(), pal.secondary, rect.width() - 8.0);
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

/// The page of profiles to choose from, over the whole screen or window: on a phone (the user's
/// ask of 2026-12-14, issue #96: it popped up as a sheet at the start) with two big pictures in
/// a row, on the desktop `whole_window()`.  `room`: Add Profile is there; `manage`: Manage
/// Profiles; `keys`: nothing is open over it.  Whether it stays open, and what was tapped.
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
    let mut open = true;
    let mut t = PickerTaps::default();
    if crate::phone::is_phone(ctx) {
        let page = crate::phone::full_page(ctx, pal, "profiles", what.title, !what.keys, |ui| {
            ui.add_space(12.0);
            let width = ui.available_width();
            let per_row = if width > 470.0 { 3 } else { 2 };
            let size = vec2(((width - 8.0 * per_row as f32) / per_row as f32).min(180.0), 190.0);
            let used = (size.x + ui.spacing().item_spacing.x) * per_row.min(what.list.len() + usize::from(what.room)) as f32;
            ui.horizontal(|ui| {
                ui.add_space(((width - used) / 2.0).max(0.0));
                ui.vertical(|ui| picker_tiles(ui, pal, &what, &Tiles { per_row, size, radius: 56.0, centred: false }, &mut t));
            });
            ui.add_space(16.0);
            ui.vertical_centered(|ui| {
                if what.manage && ui.add(egui::Button::new(RichText::new(tr!("Manage Profiles")).size(15.0)).frame(false).min_size(vec2(0.0, 44.0))).clicked() {
                    t.manage = true;
                }
            });
        });
        p.phone.page_hits = vec![("back", page.back_rect), ("title", page.title_rect)];
        p.profiles.picker_close = None;
        open = !page.back;
    } else {
        let (close, closed) = whole_window(ctx, pal, &what, &mut t);
        p.profiles.picker_close = Some(close);
        open = !closed;
    }
    if what.keys && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        open = false;
    }
    (open, t)
}

/// 2.64 (the user's ask of 2026-12-28, "Use full size for selecting profiles"; it was a small
/// window in the middle): the desktop's Who's Listening? over the whole window: the question,
/// the pictures as large as the window allows and Manage Profiles in the middle, an X at the top
/// right.  Where the X is, and whether it was clicked.
fn whole_window(ctx: &egui::Context, pal: &Palette, what: &Picker, t: &mut PickerTaps) -> (Rect, bool) {
    const BAR: f32 = 56.0; // the X's row
    const UNDER_TITLE: f32 = 32.0;
    const MANAGE: f32 = 76.0; // Manage Profiles with the room over it
    let screen = ctx.content_rect();
    let layer = egui::LayerId::new(egui::Order::Middle, egui::Id::new(PICKER_ID));
    // painted apart from the page, whose first frame egui keeps invisible: at the start nothing
    // of the profile used last is seen under it
    let whole = ctx.viewport_rect();
    ctx.layer_painter(layer).with_clip_rect(whole).rect_filled(whole, 0.0, pal.bg);
    egui::Area::new(layer.id)
        .order(layer.order)
        .fixed_pos(screen.min)
        .constrain(false)
        .fade_in(false)
        .interactable(what.keys) // (a click beside a dialog must not lift the page over it)
        .show(ctx, |ui| {
            // (the page under it is neither clicked nor scrolled)
            ui.allocate_exact_size(screen.size(), if what.keys { Sense::click() } else { Sense::hover() });
            let inner = Rect::from_min_max(screen.min + vec2(48.0, BAR), screen.max - vec2(48.0, 24.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
                let gap = vec2(ui.spacing().item_spacing.x, 16.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                let count = what.list.len() + usize::from(what.room);
                let title = ui.painter().layout(what.title.to_string(), look::title(36.0), pal.text, inner.width()).size().y;
                let others = title + UNDER_TITLE + if what.manage { MANAGE } else { 0.0 };
                let tiles = Tiles::filling(vec2(inner.width(), inner.height() - others), count, gap);
                let spare = inner.height() - others - tiles.height(count, gap.y);
                egui::ScrollArea::vertical().id_salt("profiles-page").auto_shrink([false, false]).show(ui, |ui| {
                    // in the middle of the window, not of what the X's row leaves
                    ui.add_space(((spare - BAR + 24.0) / 2.0).max(0.0));
                    ui.add(egui::Label::new(RichText::new(what.title).font(look::title(36.0)).color(pal.text)).selectable(false));
                    ui.add_space(UNDER_TITLE);
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing = gap;
                        picker_tiles(ui, pal, what, &tiles, t);
                    });
                    if what.manage {
                        ui.add_space(MANAGE - 40.0);
                        t.manage = ui.add(egui::Button::new(RichText::new(tr!("Manage Profiles")).size(15.0)).min_size(vec2(160.0, 40.0))).clicked();
                    }
                });
            });
            let corner = Rect::from_min_size(pos2(screen.right() - 48.0, screen.top() + 12.0), vec2(36.0, 36.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(corner), |ui| {
                let r = crate::icons::button(ui, crate::icons::Icon::Close, 36.0, false, true, tr!("Close"));
                (r.rect, r.clicked())
            })
            .inner
        })
        .inner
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
