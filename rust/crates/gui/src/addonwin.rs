//! Add-ons in the egui player (2.7, issue #13 item 6; Rust app only; the core's side is
//! `realhires::addons`).
//!
//! * `AddonsUi` (`Player::addons`): the installed add-ons (`addons::Addons`, opened from
//!   `addons::folder()`), the check that runs, and the messages to show.
//! * Settings → Add-ons (`Player::addons_settings_ui()`): Install from file… (the question
//!   first, `ConfirmAction::InstallAddon`; then the check in a process of its own, the app's
//!   own executable with `addons::PROBE_ARG`, `probe_command()`), Open add-ons folder, and each
//!   add-on with its switch, what it is doing, its description, its settings (drawn from
//!   its description) and Remove… (`ConfirmAction::RemoveAddon`).
//! * 2.7.0: add-on files the user puts into the add-ons folder (as themes go into theirs) are
//!   asked about once at the start (`ConfirmAction::InstallFound`, `addons_found_scan()`) and
//!   listed under "Found in the add-ons folder" with Install… until they are installed.
//! * Add-ons ▸ in a song's menu and in the menu of several chosen songs
//!   (`Player::addon_menu()`): the commands of the add-ons that run, given the songs; an
//!   answer's "notice" (or "error") is shown in a message box, its "clipboard" is copied.
//! * 2.56: what add-ons ask of the rest of the player is carried out in `addoncalls.rs`, their
//!   pages, panels, other menus and keys are in `addonpage.rs`, their pictures in
//!   `addonpictures.rs`.
//! * `Player::addons_tick()`, every frame: starts the add-ons that are on (once), tells them
//!   what is playing when it changes, and carries out their requests (play/pause, next,
//!   previous, a notice); second batch: gives the engine the add-ons that process the sound
//!   (`addons::Addons::audio()` → `Engine::set_addon_audio()`); third batch: the browser's
//!   list and download (`addonbrowser.rs`).

use std::collections::VecDeque;
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use realhires::addons::{self as a, Addons, Happening, Manifest, Status, Want};
use realhires::i18n::tr_text;
use realhires::json::Value;
use realhires::tr;

use crate::look::Palette;
use crate::miniplayer::show_window;
use crate::player::{ConfirmAction, Player};

/// The child of a check in the GUI tests: this test binary, running only `tests::probe_child`.
#[cfg(test)]
pub const CHILD_ENV: &str = "REALHIRES_ADDON_PROBE_CHILD";

/// The program that checks an add-on: the app's own executable on the desktop; on Android
/// (APK 1.1) `libaddonprobe.so` in the APK's native library folder (`crates/android`'s
/// `addon-probe`), since there the app is a library that Android's own process loaded.
fn probe_program() -> std::path::PathBuf {
    #[cfg(target_os = "android")]
    if let Some(dir) = crate::androidpaths::native_library_dir() {
        return dir.join(crate::androidpaths::ADDON_PROBE_FILE);
    }
    std::env::current_exe().unwrap_or_else(|_| "universal-music-player".into())
}

/// How the check's process is started: the app's own executable with `PROBE_ARG` (main.rs
/// runs `addons::probe_main()` then), or the phone's check program (`probe_program()`).
pub fn probe_command(addon: &str, answer: &str) -> Command {
    let mut c = realhires::probe::command(probe_program());
    #[cfg(not(test))]
    c.args([a::PROBE_ARG, addon, answer]);
    #[cfg(test)]
    {
        c.args(["--exact", "addonwin::tests::probe_child", "--nocapture", "--test-threads=1", "-q"]);
        c.env(CHILD_ENV, format!("{addon}\n{answer}"));
    }
    c
}

/// The app's side of the add-ons.
pub struct AddonsUi {
    pub list: Addons,
    started: bool,
    /// the file being checked before it is installed
    pub checking: Option<String>,
    check_rx: Option<Receiver<Result<Manifest, String>>>,
    /// message boxes waiting for the one shown to close (title, text)
    notices: VecDeque<(String, String)>,
    /// the last text an add-on had copied (tests)
    pub copied: Option<String>,
    /// what was last told about playback (state, path) and when
    told: (String, String, Option<Instant>),
    /// 2.60: ... and the second it was at
    told_at: f64,
    /// third batch: Browse add-ons… (`addonbrowser.rs`)
    pub browser: crate::addonbrowser::Browser,
    /// the add-on the browser downloaded and is being checked: the id and name the list gives
    pub(crate) expected: Option<(String, String)>,
    /// ... and its downloaded file, removed after the check
    pub(crate) downloaded: Option<std::path::PathBuf>,
    /// 2.7.0: add-on files the user put into the add-ons folder, when they were last looked
    /// for, and those to ask about (at the start)
    pub found: Vec<a::Found>,
    found_at: Option<Instant>,
    ask: VecDeque<a::Found>,
    /// 2.42: the add-on's window that is open (`addonpanel.rs`)
    pub panel: Option<crate::addonpanel::Panel>,
    /// an add-on's stage over the window (`addonstage.rs`)
    pub stage: Option<crate::addonstage::StageUi>,
    /// 2.56: its page and its panel beside the pages (`addonpage.rs`), the pictures shown, and
    /// what add-ons ask of the rest of the player (`addoncalls.rs`)
    pub page: Option<crate::addonpanel::Panel>,
    pub side: Option<crate::addonpanel::Panel>,
    pub(crate) pictures: crate::addonpictures::AddonPictures,
    pub(crate) reach: crate::addoncalls::Reach,
    /// 2.52: whether somebody uses the player (`addonidle.rs`), and the display kept on
    pub(crate) idle: crate::addonidle::IdleWatch,
    pub(crate) awake: crate::awake::Awake,
    /// Android 1.17: only what is made for a phone is offered (the tests set it too)
    pub(crate) phone: bool,
}

impl AddonsUi {
    /// A message box to show (after the one shown now).
    pub(crate) fn notice(&mut self, title: String, text: String) {
        self.notices.push_back((title, text));
    }
}

impl Default for AddonsUi {
    fn default() -> Self {
        AddonsUi {
            list: Addons::open(&a::folder()),
            started: false,
            checking: None,
            check_rx: None,
            notices: VecDeque::new(),
            copied: None,
            told: (String::new(), String::new(), None),
            told_at: 0.0,
            browser: Default::default(),
            expected: None,
            downloaded: None,
            found: vec![],
            found_at: None,
            ask: VecDeque::new(),
            panel: None,
            stage: None,
            page: None,
            side: None,
            pictures: Default::default(),
            reach: Default::default(),
            idle: Default::default(),
            awake: Default::default(),
            phone: cfg!(target_os = "android"),
        }
    }
}

/// An add-on file chosen in the system's file dialog.  Tests never open a dialog: they put
/// the file to choose in `tests::CHOSEN`, else nothing is chosen.
fn pick_addon() -> Option<std::path::PathBuf> {
    #[cfg(test)]
    {
        tests::CHOSEN.with(|c| c.borrow_mut().pop()).map(Into::into)
    }
    #[cfg(not(test))]
    {
        let ext = a::suffix(realhires::vsthost::app_system()).trim_start_matches('.');
        crate::filepick::FileDialog::new().set_title(tr!("Install add-on")).add_filter(tr!("Add-on"), &[ext]).pick_file()
    }
}

impl Player {
    /// Every frame: the add-ons start once, hear what is playing, and are answered.
    pub fn addons_tick(&mut self) {
        if !self.addons.started {
            self.addons.started = true;
            let ctx = self.ctx.clone();
            self.addons.list.set_wake(Arc::new(move || ctx.request_repaint()));
            self.addons.list.bridge.set_outputs(Arc::new(crate::audio::output_devices)); // 2.50
            self.addons.list.bridge.set_listen(self.engine.listener()); // 2.56
            #[cfg(target_os = "android")]
            self.addons.list.bridge.set_microphone(Arc::new(crate::android::microphone)); // Android 1.17
            self.addons.list.start();
            // 2.7.0: add-on files put into the add-ons folder are asked about once
            self.addons_found_scan(true);
        }
        if let Some(rx) = &self.addons.check_rx {
            if let Ok(result) = rx.try_recv() {
                self.addons.check_rx = None;
                self.addon_checked(result);
            }
        }
        self.addon_browser_tick();
        if !self.addons.list.entries.is_empty() {
            self.addons_follow();
        }
        // second batch: the add-ons that process the sound, after the VST plugins (a new chain
        // restarts the song at its position)
        let chain = self.addons.list.audio();
        self.engine.set_addon_audio(chain);
        if self.confirm.is_none() {
            if let Some((title, text)) = self.addons.notices.pop_front() {
                self.confirm = Some(ConfirmAction::Notice { title, text });
            } else if let Some(question) = self.next_addon_question() {
                self.confirm = Some(question); // 2.56
            } else if self.addons.checking.is_none() {
                if let Some(f) = self.addons.ask.pop_front() {
                    self.addons.list.mark_asked(&f);
                    self.confirm = Some(ConfirmAction::InstallFound(f.path));
                }
            }
        }
    }

    /// 2.7.0: looks for add-on files the user put into the add-ons folder (`ask`: those not
    /// asked about before are asked about, one after the other).
    pub(crate) fn addons_found_scan(&mut self, ask: bool) {
        self.addons.found = self.addons.list.found();
        self.addons.found_at = Some(Instant::now());
        if ask {
            self.addons.ask = self.addons.found.iter().filter(|f| !f.asked).cloned().collect();
        }
    }

    /// What is playing for the add-ons, and their answers and requests.
    fn addons_follow(&mut self) {
        // what is playing: told when the song or the state changes, and the position kept
        // up to date for now_playing once a second
        let (state, path) = match &self.now {
            Some(n) if n.active => (if self.engine.is_paused() { "paused" } else { "playing" }, n.path.clone()),
            _ => ("stopped", String::new()),
        };
        let since = self.addons.told.2.map(|t| t.elapsed());
        let due = since.is_none_or(|t| t >= Duration::from_secs(1));
        let position = if path.is_empty() { 0.0 } else { self.engine.position().unwrap_or(0.0) };
        // (2.60: a jump at once, for the add-ons' remotes)
        let went = since.filter(|_| state == "playing").map_or(0.0, |t| t.as_secs_f64());
        let jumped = !path.is_empty() && (position - self.addons.told_at - went).abs() > 0.6;
        if state != self.addons.told.0 || path != self.addons.told.1 || (due && state == "playing") || jumped {
            let song = if path.is_empty() {
                Value::Null
            } else {
                self.lib.track(&path).map(a::song_json).unwrap_or_else(|| a::path_json(&path))
            };
            self.addons.list.playback(state, song, position);
            self.addons.told = (state.to_string(), path, Some(Instant::now()));
            self.addons.told_at = position;
        }
        self.addons.list.bridge.set_output(&self.scanner.cfg.output_device); // 2.50
        // 2.60: for the remotes of the add-ons on paired devices
        self.addons.list.bridge.remotes.set_open(self.addons.stage.as_ref().map_or("", |s| s.addon.as_str()));
        for h in self.addons.list.poll() {
            match h {
                Happening::Answer { id, name, answer, idle: true, .. } => self.idle_stage_says(&id, &name, &answer), // 2.52
                Happening::Answer { id, name, answer, update, afar, .. } => {
                    self.addon_says(&id, &name, &answer, update);
                    // 2.60: a paired device opens its screen, which nobody would see in a minimised window
                    if afar && answer.get("stage").and_then(Value::as_bool) == Some(true) {
                        show_window(&self.ctx);
                    }
                }
                Happening::Request { name, request } => match request.call.as_str() {
                    "play_pause" => self.toggle_play(),
                    "play" if !self.is_playing() => self.toggle_play(),
                    "pause" if self.is_playing() => self.toggle_play(),
                    "next" => self.next(),
                    "previous" => self.previous(),
                    "play_song" => self.addon_plays(&name, &request.data),
                    "restart_sound" => self.engine.restart_sound(),
                    "seek" => self.addon_seeks(&request.data), // 2.47
                    "full_screen" => self.stage_full_screen(&request.addon, &request.data),
                    // 2.50: the setting Output device, as Settings and the Playback info change it
                    "sound_output" => {
                        let output = request.data.get("output").and_then(Value::as_str).unwrap_or("").to_string();
                        self.change_settings(|s| s.output_device = output.clone());
                    }
                    "notify" => self.addons.notices.push_back((name, request.text)),
                    // 2.42: a transition to another song (`transitions.rs`)
                    "transition" => self.addon_transition(&request.addon, &request.data),
                    "cancel_transition" => self.cancel_transition(),
                    _ => {}
                },
                Happening::Scene { click, scene } => self.scene_answer(click, scene),
                Happening::Failed(text) => self.addons.notices.push_back((tr!("Add-ons").to_string(), tr_text(&text))),
            }
        }
        // 2.56: what they ask of the rest of the player, and what has changed of it
        self.addon_asks();
        self.addon_places_tick();
        self.addon_changes();
    }

    /// Install from file…: the file, then the question (`ConfirmAction::InstallAddon`).
    pub fn install_addon_dialog(&mut self) {
        if crate::folderbrowse::in_app() {
            let ext = a::suffix(realhires::vsthost::app_system()).trim_start_matches('.').to_string();
            self.open_file_browser(crate::folderbrowse::Import::Addon, tr!("Install add-on"), &[ext.as_str()]);
            return;
        }
        if let Some(path) = pick_addon() {
            self.confirm = Some(ConfirmAction::InstallAddon(path.to_string_lossy().into_owned()));
        }
    }

    /// The question was answered with Install: the file is checked in a process of its own.
    pub fn install_addon(&mut self, path: &str) {
        if self.addons.checking.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let (file, ctx) = (path.to_string(), self.ctx.clone());
        let _ = std::thread::Builder::new().name("addon-check".into()).spawn(move || {
            let _ = tx.send(a::probe(&file, probe_command, a::PROBE_TIMEOUT));
            ctx.request_repaint();
        });
        self.addons.checking = Some(path.to_string());
        self.addons.check_rx = Some(rx);
    }

    fn addon_checked(&mut self, result: Result<Manifest, String>) {
        let Some(path) = self.addons.checking.take() else { return };
        // third batch: a downloaded add-on must be the one the list names
        let expected = self.addons.expected.take();
        let said = result.and_then(|m| match &expected {
            Some((id, name)) if m.id != *id => Err(realhires::addonindex::not_the_listed(name, &m.id)),
            _ => self.addons.list.install(&path, m),
        });
        if let Some(file) = self.addons.downloaded.take() {
            let _ = std::fs::remove_file(file);
        }
        self.addons_found_scan(false); // (an installed file put into the folder is gone from it)
        let text = match said {
            Ok(t) | Err(t) => tr_text(&t),
        };
        self.addons.notices.push_back((tr!("Install add-on").to_string(), text));
    }

    /// The question was answered with Remove.
    pub fn remove_addon(&mut self, id: &str) {
        self.addons.list.remove(id);
    }

    /// Add-ons ▸ in the menu of `paths`: the commands of the add-ons that run.
    pub fn addon_menu(&mut self, ui: &mut Ui, paths: &[String]) {
        let commands = self.addons.list.commands();
        self.addon_commands(ui, commands, &Value::Null, paths);
    }

    /// 2.56: a button among an add-on's settings.
    fn addon_setting_pressed(&mut self, id: &str, key: &str) {
        if let Value::Object(mut m) = realhires::addonwindow::input_json(key, true.into()) {
            m.push(("in".into(), "settings".into()));
            self.addons.list.send(id, &Value::Object(m), Want::Everything);
        }
    }

    /// Settings → Add-ons.
    pub fn addons_settings_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        ui.horizontal_wrapped(|ui| {
            let busy = self.addons.checking.is_some() || self.addons.browser.downloading.is_some();
            // third batch: the add-ons of the list in the player's repository
            if ui.button(tr!("Browse add-ons…")).clicked() {
                self.open_addon_browser();
            }
            if ui.add_enabled(!busy, egui::Button::new(tr!("Install from file…"))).clicked() {
                self.install_addon_dialog();
            }
            let dir = self.addons.list.dir.clone();
            // APK 1.1: a phone's add-ons folder is the app's own, which no file manager opens
            let can_open = !cfg!(target_os = "android");
            if can_open && ui.button(tr!("Open add-ons folder")).on_hover_text(dir.to_string_lossy()).clicked() {
                match std::fs::create_dir_all(&dir) {
                    Ok(()) => crate::style::open_with_default_app(&dir.to_string_lossy()),
                    Err(e) => self.addons.notices.push_back((
                        tr!("Add-ons").to_string(),
                        tr!("The add-ons folder {folder} could not be opened: {error}", folder = dir.display(), error = e),
                    )),
                }
            }
        });
        ui.label(RichText::new(tr_text(a::note())).color(pal.secondary));
        if let Some(file) = &self.addons.checking {
            ui.label(RichText::new(tr!("Checking {file}…", file = a::file_name(file))).color(pal.secondary));
        }
        if !self.addons.list.note.is_empty() {
            ui.label(RichText::new(tr_text(&self.addons.list.note)).color(crate::style::error_color(pal)));
        }
        // 2.7.0: add-on files put into the add-ons folder (looked for again every 2 seconds here)
        if self.addons.found_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
            self.addons_found_scan(false);
        }
        if !self.addons.found.is_empty() {
            ui.add_space(10.0);
            ui.label(RichText::new(tr!("Found in the add-ons folder")).strong().color(pal.text));
            ui.label(RichText::new(tr_text(a::FOUND_NOTE)).small().color(pal.secondary));
            let busy = self.addons.checking.is_some() || self.addons.browser.downloading.is_some();
            for f in self.addons.found.clone() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&f.file).color(pal.text));
                    if ui.add_enabled(!busy, egui::Button::new(tr!("Install…"))).clicked() {
                        self.confirm = Some(ConfirmAction::InstallFound(f.path.clone()));
                    }
                });
            }
        }
        ui.add_space(10.0);
        if self.addons.list.entries.is_empty() {
            ui.label(RichText::new(tr_text(a::NONE_YET)).color(pal.secondary));
            return;
        }
        let entries = self.addons.list.entries.clone();
        for e in &entries {
            let id = e.id().to_string();
            let m = &e.manifest;
            egui::Frame::new()
                .fill(pal.zebra)
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let mut on = e.on;
                        if ui.checkbox(&mut on, RichText::new(m.title()).strong().color(pal.text)).changed() {
                            self.addons.list.set_on(&id, on);
                        }
                        if !m.author.is_empty() {
                            ui.label(RichText::new(tr!("by {author}", author = m.author)).color(pal.secondary));
                        }
                    });
                    let (status, bad) = match self.addons.list.status(&id) {
                        Status::Running => (tr!("Running").to_string(), false),
                        Status::Starting => (tr!("Starting…").to_string(), false),
                        Status::Off => (tr!("Switched off").to_string(), false),
                        Status::Failed(why) => (tr!("Did not start: {why}", why = tr_text(&why)), true),
                    };
                    ui.label(RichText::new(status).color(if bad { crate::style::error_color(pal) } else { pal.secondary }));
                    if !m.description.is_empty() {
                        ui.label(RichText::new(&m.description).color(pal.text));
                    }
                    if m.dsp {
                        // second batch: what it does to the sound
                        ui.label(RichText::new(tr!("Processes the sound, after the VST plugins.")).color(pal.secondary));
                    }
                    if m.scene {
                        ui.label(RichText::new(tr!("Shows an animation when you click an album.")).color(pal.secondary));
                    }
                    if m.stage && self.addon_fits(m) {
                        ui.label(RichText::new(tr!("Shows a screen of its own over the player while a song plays.")).color(pal.secondary));
                    }
                    if m.remote && !self.addons.phone {
                        // 2.60 (`addonremote.rs`)
                        ui.label(RichText::new(tr!("Can be worked from a paired phone or computer.")).color(pal.secondary));
                    }
                    if !m.commands.is_empty() && !self.addons.phone {
                        // 2.56: with the keys that run them (a phone's menus have none)
                        let mac = cfg!(target_os = "macos");
                        let titles: Vec<String> = m
                            .commands
                            .iter()
                            .map(|c| match c.key.as_str() {
                                "" => c.title.clone(),
                                key if mac => format!("{} (⌥⌘{key})", c.title),
                                key => format!("{} (Ctrl+Alt+{key})", c.title),
                            })
                            .collect();
                        ui.label(RichText::new(tr!("In the menus: {commands}", commands = titles.join(", "))).color(pal.secondary));
                    }
                    if !m.settings.is_empty() {
                        ui.add_space(6.0);
                        egui::Grid::new(("addon-settings", &id)).num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                            for s in &m.settings {
                                // 2.56: a note, and a button the add-on is told of
                                if s.kind == "note" {
                                    ui.label("");
                                    ui.add(egui::Label::new(RichText::new(&s.label).color(pal.secondary)).wrap());
                                    ui.end_row();
                                    continue;
                                }
                                if s.kind == "button" {
                                    ui.label("");
                                    let running = self.addons.list.status(&id) == Status::Running;
                                    let r = ui.add_enabled(running, egui::Button::new(&s.label));
                                    if if s.help.is_empty() { r } else { r.on_hover_text(&s.help) }.clicked() {
                                        self.addon_setting_pressed(&id, &s.key);
                                    }
                                    ui.end_row();
                                    continue;
                                }
                                let label = ui.label(&s.label);
                                if !s.help.is_empty() {
                                    label.on_hover_text(&s.help);
                                }
                                let now = e.settings.get(&s.key).cloned().unwrap_or_else(|| s.default.clone());
                                if let Some(v) = setting_widget(ui, s, &now, &id) {
                                    self.addons.list.set_setting(&id, &s.key, v);
                                }
                                ui.end_row();
                            }
                        });
                    }
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        // 2.42: its window (the desktop's)
                        let running = self.addons.list.status(&id) == Status::Running;
                        if m.window && !self.addons.phone && ui.add_enabled(running, egui::Button::new(tr!("Open…"))).clicked() {
                            self.open_addon_window(&id);
                        }
                        if m.stage && self.addon_fits(m) && ui.add_enabled(running, egui::Button::new(tr!("Open its screen"))).clicked() {
                            self.open_addon_stage(&id);
                        }
                        // 2.56
                        if m.page && !self.addons.phone && ui.add_enabled(running, egui::Button::new(tr!("Open its page"))).clicked() {
                            self.go(crate::player::Page::Addon(id.clone()));
                        }
                        if m.side && !self.addons.phone && ui.add_enabled(running, egui::Button::new(tr!("Show its panel"))).clicked() {
                            self.open_addon_side(&id);
                        }
                        if m.settings.iter().any(|s| s.holds_a_value()) && ui.button(tr!("Restore its settings")).clicked() {
                            self.addons.list.reset_settings(&id);
                        }
                        if m.homepage.starts_with("https://") || m.homepage.starts_with("http://") {
                            if ui.button(tr!("Web page")).on_hover_text(&m.homepage).clicked() {
                                let _ = crate::web::open_url(&m.homepage);
                            }
                        }
                        if ui.button(tr!("Remove…")).clicked() {
                            self.confirm = Some(ConfirmAction::RemoveAddon(id.clone(), m.name.clone()));
                        }
                    });
                });
            ui.add_space(8.0);
        }
    }
}

/// The widget of an add-on's setting; Some(new value) when it was changed.
fn setting_widget(ui: &mut Ui, s: &a::SettingDef, now: &Value, id: &str) -> Option<Value> {
    match s.kind.as_str() {
        "toggle" => {
            let mut on = now.as_bool().unwrap_or(false);
            ui.checkbox(&mut on, "").changed().then_some(Value::Bool(on))
        }
        "number" => {
            let mut n = now.as_f64().unwrap_or(0.0);
            // whole numbers without decimals, others with at most three
            let mut drag = egui::DragValue::new(&mut n).speed(0.1).custom_formatter(|v, _| {
                let t = format!("{v:.3}");
                t.trim_end_matches('0').trim_end_matches('.').to_string()
            });
            if let (Some(lo), Some(hi)) = (s.min, s.max) {
                drag = drag.range(lo..=hi).speed(((hi - lo) / 200.0).max(0.01));
            }
            ui.add(drag).changed().then_some(Value::Float(n))
        }
        "choice" => {
            let mut pick = now.as_str().unwrap_or("").to_string();
            let before = pick.clone();
            egui::ComboBox::from_id_salt(("addon-choice", id, &s.key)).selected_text(&pick).show_ui(ui, |ui| {
                for c in &s.choices {
                    ui.selectable_value(&mut pick, c.clone(), c);
                }
            });
            (pick != before).then_some(Value::Str(pick))
        }
        // 2.56
        "colour" => {
            let mut rgb = crate::addonpanel::rgb_of(now.as_str().unwrap_or(""));
            let changed = ui.color_edit_button_srgb(&mut rgb).changed();
            changed.then(|| Value::Str(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])))
        }
        "file" | "folder" => {
            let mut text = now.as_str().unwrap_or("").to_string();
            ui.horizontal(|ui| {
                let typed = ui.add(egui::TextEdit::singleline(&mut text).desired_width(240.0)).changed();
                let chosen = ui.button(tr!("Choose…")).clicked().then(|| match s.kind.as_str() {
                    "file" => crate::addonpanel::choose_file(&s.label, &s.choices),
                    _ => crate::addonpanel::choose_folder(&s.label, None, &[]),
                });
                chosen.flatten().or(typed.then_some(text)).map(Value::Str)
            })
            .inner
        }
        kind => {
            let mut text = now.as_str().unwrap_or("").to_string();
            let r = ui.add(egui::TextEdit::singleline(&mut text).password(kind == "secret").desired_width(240.0));
            r.changed().then_some(Value::Str(text))
        }
    }
}

/// The question's title, text and button for an add-on (`player.rs` draws it).
pub fn question(action: &ConfirmAction) -> Option<(String, String, String)> {
    match action {
        ConfirmAction::InstallAddon(path) => Some((
            tr!("Install add-on").to_string(),
            tr_text(&a::install_question(&a::file_name(path))),
            tr!("Install").to_string(),
        )),
        // 2.7.0: a file the user put into the add-ons folder
        ConfirmAction::InstallFound(path) => Some((
            tr!("Install add-on").to_string(),
            tr_text(&a::found_question(&a::file_name(path))),
            tr!("Install").to_string(),
        )),
        // third batch: from the browser (the add-on's name and version)
        ConfirmAction::InstallListed(_, title) => {
            Some((tr!("Install add-on").to_string(), tr_text(&a::install_question(title)), tr!("Install").to_string()))
        }
        ConfirmAction::RemoveAddon(_, name) => {
            Some((tr!("Remove add-on").to_string(), tr_text(&a::remove_question(name)), tr!("Remove").to_string()))
        }
        _ => None,
    }
}

#[cfg(test)]
pub mod tests {
    thread_local! {
        /// the files the next Install from file… chooses (last first)
        pub(crate) static CHOSEN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    #[test]
    fn probe_child() {
        // (does nothing unless a test started this binary as a check's process)
        if let Ok(args) = std::env::var(super::CHILD_ENV) {
            let args: Vec<String> = args.split('\n').map(str::to_string).collect();
            realhires::addons::probe_main(&args);
        }
    }
}
