//! 2.56: an add-on's page (`"page"`), which the sidebar and the Library page open like the
//! player's own, and its panel beside the pages (`"side"`), both made of the controls of
//! `realhires::addonwindow` (`addonpanel::board_ui()`); the commands add-ons put into the menus of
//! albums, artists, playlists and so on and into the playback bar's More; and the keys: a
//! command's own (with Ctrl+Alt, on a Mac Cmd+Option) and those that an open stage, page, panel or
//! window asks for.  All of it is the desktop's.  A phone offers the screens of the add-ons made for
//! one (Android 1.17, `Manifest::phone`) and nothing else of these, no line in a menu either (the
//! user's rule of 2026-12-14).

use egui::{Event, Frame, Key, Margin, Modifiers, RichText, Ui};
use realhires::addonreach::key_json;
use realhires::addons::{self as a, Status, Want};
use realhires::addonwindow::{self as w, Place, Window, Wish};
use realhires::i18n::tr_text;
use realhires::json::{Obj, Value};
use realhires::tr;

use crate::addonpanel::{board_ui, Panel};
use crate::icons::{self, Icon};
use crate::look::{self, Palette};
use crate::player::{Page, Player};

/// How wide the panel is when the add-on does not say, and at least and at most.
const SIDE_WIDTH: f32 = 320.0;
const SIDE_LEAST: f32 = 200.0;
const SIDE_MOST: f32 = 640.0;
/// The page beside the panel keeps this much.
const PAGE_KEEPS: f32 = 320.0;

impl Player {
    /// Whether the add-on's screen is offered here.
    pub(crate) fn addon_fits(&self, m: &a::Manifest) -> bool {
        !self.addons.phone || m.phone
    }

    fn addon_has(&self, addon: &str, what: impl Fn(&a::Manifest) -> bool) -> bool {
        !self.addons.phone && self.addons.list.entry(addon).is_some_and(|e| what(&e.manifest))
    }

    pub(crate) fn addon_has_page(&self, addon: &str) -> bool {
        self.addon_has(addon, |m| m.page)
    }

    /// The running add-ons with an entry in the sidebar and on the Library page: those with a
    /// page or a screen of their own.
    pub(crate) fn entry_addons(&self) -> Vec<String> {
        let runs = |id: &str| matches!(self.addons.list.status(id), Status::Running | Status::Starting);
        let opens = |m: &a::Manifest| (m.page && !self.addons.phone) || (m.stage && self.addon_fits(m));
        let shown = |e: &&a::Entry| opens(&e.manifest) && runs(e.id());
        self.addons.list.entries.iter().filter(shown).map(|e| e.id().to_string()).collect()
    }

    /// What an add-on's answer says of its page and its panel (`update`: it opens neither).
    pub(crate) fn addon_places_say(&mut self, addon: &str, answer: &Value, update: bool) {
        let here = self.page == Page::Addon(addon.to_string());
        let opens = !update && !here && self.addon_has_page(addon);
        if here && self.addons.page.as_ref().is_none_or(|p| p.addon != addon) && self.addon_has_page(addon) {
            // (it may answer between the click on its entry and the page's first frame)
            self.close_addon_page(); // (another add-on's)
            self.addons.page = Some(Panel::new(addon, Place::Page, Window::default()));
        }
        let page = self.addons.page.as_mut().filter(|p| here && p.addon == addon);
        match (w::wish_for(answer, Place::Page), page) {
            (Some(Wish::Show(window)), Some(page)) => page.follow(window),
            (Some(wish @ (Wish::Show(_) | Wish::Open)), None) if opens => {
                self.go(Page::Addon(addon.to_string()));
                if let Wish::Show(window) = wish {
                    self.close_addon_page(); // (another add-on's)
                    self.addons.page = Some(Panel::new(addon, Place::Page, window));
                }
            }
            (Some(Wish::Close), _) if here => {
                self.go_back();
                if self.page == Page::Addon(addon.to_string()) {
                    self.go(Page::Library);
                }
            }
            _ => {}
        }
        let side = self.addons.side.as_mut().filter(|p| p.addon == addon);
        match (w::wish_for(answer, Place::Side), side) {
            (Some(Wish::Show(window)), Some(side)) => side.follow(window),
            (Some(Wish::Show(window)), None) if !update => self.show_addon_side(addon, window),
            (Some(Wish::Open), None) if !update => self.open_addon_side(addon),
            (Some(Wish::Close), Some(_)) => self.close_addon_side(),
            _ => {}
        }
    }

    /// Every frame: a page that was left is told so.
    pub(crate) fn addon_places_tick(&mut self) {
        let left = |p: &Panel| self.page != Page::Addon(p.addon.clone());
        if self.addons.page.as_ref().is_some_and(left) {
            self.close_addon_page();
        }
        self.addons.pictures.tidy(&self.addons.list.bridge.pictures);
    }

    fn close_addon_page(&mut self) {
        if let Some(p) = self.addons.page.take() {
            self.addons.list.send(&p.addon, &w::place_json(Place::Page, "closed", 0.0, 0.0), Want::Nothing);
        }
    }

    /// Show its panel in Settings → Add-ons, or the add-on's own wish.
    pub(crate) fn open_addon_side(&mut self, addon: &str) {
        self.show_addon_side(addon, Window::default());
    }

    fn show_addon_side(&mut self, addon: &str, window: Window) {
        if self.addon_has(addon, |m| m.side) && self.addons.list.status(addon) == Status::Running {
            self.close_addon_side(); // (another add-on's)
            self.addons.side = Some(Panel::new(addon, Place::Side, window));
        }
    }

    pub(crate) fn close_addon_side(&mut self) {
        if let Some(p) = self.addons.side.take() {
            self.addons.list.send(&p.addon, &w::place_json(Place::Side, "closed", 0.0, 0.0), Want::Nothing);
        }
    }

    /// The page of the add-on `id`.
    pub(crate) fn addon_page(&mut self, ui: &mut Ui, pal: &Palette, id: &str) {
        let ctx = ui.ctx().clone();
        let name = self.addons.list.entry(id).map(|e| e.manifest.name.clone()).unwrap_or_default();
        let status = self.addons.list.status(id);
        if status != Status::Running {
            self.addons.page = None;
            let text = match status {
                Status::Starting => tr!("Starting…").to_string(),
                Status::Failed(why) => tr!("Did not start: {why}", why = tr_text(&why)),
                _ => tr!("This add-on is not running. Settings → Add-ons switches it on.").to_string(),
            };
            if !name.is_empty() {
                ui.label(RichText::new(name).font(look::title(28.0)).color(pal.text));
                ui.add_space(12.0);
            }
            ui.label(RichText::new(text).color(pal.secondary));
            return;
        }
        if self.addons.page.as_ref().is_some_and(|p| p.addon != id) {
            self.close_addon_page();
        }
        let mut panel = self.addons.page.take().unwrap_or_else(|| Panel::new(id, Place::Page, Window::default()));
        panel.catch_up(&ctx);
        if !panel.window.title.is_empty() {
            ui.label(RichText::new(panel.window.title.as_str()).font(look::title(28.0)).color(pal.text));
            ui.add_space(12.0);
        }
        self.addon_board(ui, pal, &mut panel);
        self.addons.page = Some(panel);
    }

    /// The panel at the right of the pages, when an add-on has opened it.
    pub(crate) fn addon_side_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let Some(mut panel) = self.addons.side.take() else { return };
        if self.addons.phone || self.addons.list.status(&panel.addon) != Status::Running {
            return; // switched off or removed
        }
        panel.catch_up(ui.ctx());
        let most = (ui.available_width() - PAGE_KEEPS).clamp(SIDE_LEAST, SIDE_MOST);
        let width = if panel.window.width > 0.0 { panel.window.width } else { SIDE_WIDTH };
        let mut open = true;
        // (the width the add-on asks for counts when it says so for the first time)
        egui::Panel::right(egui::Id::unique(("player-addon-side", &panel.addon, width as i32)))
            .default_size(width.clamp(SIDE_LEAST, most))
            .size_range(SIDE_LEAST..=most)
            .resizable(true)
            .frame(Frame::new().fill(pal.sidebar).inner_margin(Margin::same(14)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let name = self.addons.list.entry(&panel.addon).map(|e| e.manifest.name.clone()).unwrap_or_default();
                    let title = if panel.window.title.is_empty() { name } else { panel.window.title.clone() };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close = icons::button(ui, Icon::Close, 26.0, false, true, tr!("Close"));
                        panel.bench.rects.insert("close".into(), close.rect);
                        open = !close.clicked();
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(title).font(look::title(16.0)).color(pal.text)).truncate());
                        });
                    });
                });
                ui.add_space(6.0);
                self.addon_board(ui, pal, &mut panel);
            });
        self.addons.side = Some(panel);
        if !open {
            self.close_addon_side();
        }
    }

    /// The controls of a page or a panel in the room that is left, and what the user does there.
    fn addon_board(&mut self, ui: &mut Ui, pal: &Palette, panel: &mut Panel) {
        let ctx = ui.ctx().clone();
        let room = ui.available_size();
        let bar = ui.spacing().scroll.allocated_width();
        let width = (room.x - bar).max(80.0);
        panel.tell_room(self, &ctx, egui::vec2(width, room.y));
        let mut told = vec![];
        board_ui(self, ui, pal, panel, width, room.y, room.y - 40.0, &mut told);
        panel.tell(self, &ctx, told);
        if panel.picks() && self.confirm.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            panel.stop_picking();
        }
    }

    // ------------------------------------------------------------------ the menus ---
    /// The commands of add-ons for an album, an artist, a playlist and so on (`place`: one of
    /// `addonreach::PLACES`; `id`: its own, as `library` gives it), in its menu.
    pub(crate) fn addon_menu_of(&mut self, ui: &mut Ui, place: &str, id: &str, name: &str, songs: &[String]) {
        if self.addons.phone || crate::phone::is_phone(ui.ctx()) {
            return;
        }
        let of = Obj::new().put("of", place).put("id", id).put("name", name).build();
        let commands = self.addons.list.commands_for(place);
        self.addon_commands(ui, commands, &of, songs);
    }

    /// Add-ons ▸ with these commands, given the songs (`of`: whose songs they are, or Null).
    pub(crate) fn addon_commands(&mut self, ui: &mut Ui, commands: Vec<(String, String, String, String)>, of: &Value, songs: &[String]) {
        if commands.is_empty() {
            return;
        }
        ui.menu_button(tr!("Add-ons"), |ui| {
            let several = commands.iter().any(|c| c.0 != commands[0].0);
            let mut last = String::new();
            for (id, name, command, title) in &commands {
                if several && *id != last {
                    if !last.is_empty() {
                        ui.separator();
                    }
                    ui.label(RichText::new(name).weak());
                    last = id.clone();
                }
                if ui.button(title).clicked() {
                    self.run_addon_command(id, command, of, songs);
                    ui.close();
                }
            }
        });
    }

    /// The commands for the player itself, in the playback bar's More.
    pub(crate) fn addon_player_menu(&mut self, ui: &mut Ui) {
        let commands = self.addons.list.commands_for("player");
        if self.addons.phone || commands.is_empty() {
            return;
        }
        if self.now.is_some() {
            ui.separator();
        }
        let songs: Vec<String> = self.now.iter().map(|n| n.path.clone()).collect();
        for (id, _, command, title) in commands {
            if ui.button(title).clicked() {
                self.run_addon_command(&id, &command, &Value::Null, &songs);
                ui.close();
            }
        }
    }

    fn run_addon_command(&mut self, id: &str, command: &str, of: &Value, songs: &[String]) {
        let songs = songs.iter().map(|p| self.lib.track(p).map(a::song_json).unwrap_or_else(|| a::path_json(p))).collect();
        self.addons.list.command_of(id, command, of.clone(), songs);
    }

    // ------------------------------------------------------------------- the keys ---
    /// The songs a command's key is for: those chosen in the list shown, else the one playing.
    fn songs_for_a_key(&self) -> Vec<String> {
        let mut songs: Vec<String> = self.selected_songs.iter().cloned().collect();
        songs.sort();
        if songs.is_empty() {
            songs.extend(self.selected_song.clone());
        }
        songs.retain(|p| self.lib.has(p));
        if songs.is_empty() {
            songs.extend(self.now.as_ref().map(|n| n.path.clone()));
        }
        songs
    }

    /// Every frame, before the player's own keys (`keys()`): those of the add-ons, unless
    /// something is being typed.
    pub(crate) fn addon_keys(&mut self, ctx: &egui::Context) {
        if self.addons.phone || self.addons.list.entries.is_empty() || self.confirm.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let runs = |id: &str| self.addons.list.status(id) == Status::Running;
        let mut pressed = vec![];
        for e in self.addons.list.entries.iter().filter(|e| runs(e.id())) {
            for c in e.manifest.commands.iter().filter(|c| !c.key.is_empty()) {
                if Key::from_name(&c.key).is_some_and(|k| ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::ALT, k))) {
                    pressed.push((e.id().to_string(), c.id.clone()));
                }
            }
        }
        for (id, command) in pressed {
            let songs = self.songs_for_a_key();
            self.run_addon_command(&id, &command, &Value::Null, &songs);
        }
        // the keys asked for by what is open, the one in front first
        let stage = self.addons.stage.as_ref().and_then(|s| Some((s.addon.clone(), "stage", s.shown.as_ref()?.keys.clone())));
        let places = [&self.addons.panel, &self.addons.page, &self.addons.side];
        let of = |p: &Panel| (p.addon.clone(), p.place.name(), p.window.keys.clone());
        let asked: Vec<_> = stage.into_iter().chain(places.into_iter().flatten().map(of)).filter(|(_, _, keys)| !keys.is_empty()).collect();
        if asked.is_empty() {
            return;
        }
        let mut told = vec![];
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let Event::Key { key, pressed, repeat, modifiers, .. } = e else { return true };
                // (told by the name it was asked for: egui knows several for some keys)
                let named = |keys: &[String]| keys.iter().find(|k| Key::from_name(k) == Some(*key)).cloned();
                let whose = asked.iter().filter(|_| modifiers.is_none()).find_map(|(addon, place, keys)| Some((addon, place, named(keys)?)));
                let Some((addon, place, name)) = whose else { return true };
                told.push((addon.clone(), key_json(place, &name, *pressed, *repeat)));
                false
            })
        });
        for (addon, message) in told {
            self.addons.list.send(&addon, &message, Want::Everything);
        }
    }
}
