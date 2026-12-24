//! 2.14 (issue #13 item 7) in the player: the equalizer chosen by the output device or the
//! kind of device (core `deviceeq`, `PlayerState::use_device_eq()`).  The user's rules of
//! 2026-12-08: each device has a fixed paired preset (its default EQ); an EQ picked by hand
//! lasts only for that session and never changes the pairing, so the next launch of the app
//! (or a change of output device) goes back to the paired preset.  2026-12-09, "Device EQ
//! should win": while a paired preset is in use, the songs' own equalizers are not sent to the
//! audio engine (`PlayerState::song_eq_states()`), so it plays every song.
//!
//! The output device is the one chosen in Settings → Playback → Output device, or with "the
//! system's default" the system's default device, asked for by a short thread every few
//! seconds while it matters (a pairing exists and a song plays, or the Equalizer window or
//! page is open).  Every frame (`ui()` and `logic()`), `device_eq_tick()` applies the device's pairing
//! when the device or its pairing changed, and only then, so a change by hand stays until then.
//! The Equalizer window pairs the device in use, or every device of its kind, with Off, a
//! built-in preset or one of the user's own, and lists the other pairings to remove them.

use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use egui::{RichText, Ui};
use realhires::deviceeq::{self, device_key, kind_key, kind_of};
use realhires::eq::EqState;
use realhires::i18n;
use realhires::tr;

use crate::look::Palette;
use crate::player::Player;

/// How often the system's default output device is asked for while it matters.
const ASK_EVERY: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct DeviceEq {
    /// the output device the equalizer follows (None: not known yet)
    pub device: Option<String>,
    /// what was applied last: the device, and its pairing's key and what it plays with
    applied: Option<(String, Option<(String, Option<EqState>)>)>,
    /// the system's default output device as last asked (`audio::default_device_name()`)
    default_name: Option<String>,
    default_rx: Option<Receiver<Option<String>>>,
    default_asked: Option<Instant>,
    /// where the Equalizer window drew its pairing menus ("device", "kind") and the other
    /// pairings' Remove buttons ("remove:<key>"), for the tests
    pub rects: Vec<(String, egui::Rect)>,
}

/// What the Equalizer window's rows show (taken before it is drawn).
pub struct DeviceView {
    pub(crate) device: Option<String>,
    kind: Option<&'static str>,
    /// the choices of the device's and the kind's pairing ("" not paired)
    own: String,
    of_kind: String,
    /// the key of the pairing in use ("" none)
    in_use: String,
    /// the other pairings: (key, choice)
    others: Vec<(String, String)>,
    /// (choice, text): Not paired, Off, the built-in presets, the user's own
    choices: Vec<(String, String)>,
    mine: usize,
}

/// A pairing's choice as shown: Not paired, Off or the preset's name.
fn choice_text(view: &DeviceView, choice: &str) -> String {
    view.choices.iter().find(|(c, _)| c == choice).map(|(_, t)| t.clone()).unwrap_or_else(|| crate::eqwin::song_eq_label(choice))
}

/// A pairing's key as shown: the device's name, or "All Headphones" for a kind.
fn key_text(key: &str) -> String {
    if deviceeq::is_kind_key(key) {
        tr!("All {kind}", kind = i18n::tr(deviceeq::key_name(key)))
    } else {
        deviceeq::key_name(key).to_string()
    }
}

impl Player {
    /// Every frame: the output device's pairing becomes the equalizer when the device (or its
    /// pairing) changed since it was applied.
    pub(crate) fn device_eq_tick(&mut self) {
        self.state.device_wins = realhires::deviceeq::device_wins(&self.scanner.cfg.device_eq_wins);
        self.ask_default_device();
        let Some(device) = self.output_device_now() else { return };
        let want = Some((device.clone(), self.state.device_eq_state(&device)));
        if self.device_eq.applied == want {
            return;
        }
        self.device_eq.applied = want;
        self.device_eq.device = Some(device.clone());
        let used = self.state.use_device_eq(&device);
        // (Debug mode, Android 1.3.1: the user's report of 2026-12-15 that the music became
        // louder on Bluetooth when a video app was opened; a change of device or pairing changes
        // the equalizer, and with it how loud the songs are)
        realhires::applog::debug(
            "equalizer",
            &format!("The output device is {device}; {}.", if used { "its paired equalizer is used" } else { "no equalizer is paired with it" }),
        );
        if used {
            self.set_eq();
        }
        self.sync_song_eq(); // a pairing in use silences the songs' own equalizers
    }

    /// The output device the equalizer follows now: the one chosen in Settings (2.50.2: or the one
    /// the sound goes to instead while it isn't connected), else the system's default as last
    /// asked; while the songs play on a network player, the one before (that player is not an
    /// output device of this computer).
    fn output_device_now(&self) -> Option<String> {
        if self.engine.remote().is_some() {
            return self.device_eq.device.clone();
        }
        let chosen = self.scanner.cfg.output_device.trim();
        if !chosen.is_empty() {
            return Some(self.engine.instead().unwrap_or_else(|| chosen.to_string()));
        }
        self.device_eq.default_name.clone()
    }

    /// The system's default output device, asked for by a short thread while it matters.
    fn ask_default_device(&mut self) {
        if let Some(rx) = &self.device_eq.default_rx {
            match rx.try_recv() {
                Ok(name) => {
                    self.device_eq.default_name = name;
                    self.device_eq.default_rx = None;
                }
                Err(TryRecvError::Disconnected) => self.device_eq.default_rx = None,
                Err(TryRecvError::Empty) => return,
            }
        }
        // (Android 1.4.0, the user's report of 2026-12-16, "Why output unknown?": the EQ tab is
        // the Equalizer page, not the window, so its "Output device" said "Not known yet" while
        // nothing was paired, though the output line above it named the earphones)
        let matters = self.eq_open
            || self.page == crate::player::Page::Equalizer
            || (!self.state.device_eq.is_empty() && (self.is_playing() || self.device_eq.default_asked.is_none()));
        if !self.scanner.cfg.output_device.trim().is_empty() || !matters {
            return;
        }
        if self.device_eq.default_asked.is_some_and(|t| t.elapsed() < ASK_EVERY) {
            return;
        }
        self.device_eq.default_asked = Some(Instant::now());
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("default-output".into()).spawn(move || {
            let _ = tx.send(crate::audio::default_device_name());
            ctx.request_repaint();
        });
        if spawned.is_ok() {
            self.device_eq.default_rx = Some(rx);
        }
    }

    /// Tests: whether the system's default output device was asked for.
    #[cfg(test)]
    pub fn default_device_asked(&self) -> bool {
        self.device_eq.default_asked.is_some()
    }

    /// Pair a device or a kind of device with a choice ("" unpairs it); the device in use
    /// follows at once when its pairing changed.
    pub fn pair_device(&mut self, key: &str, choice: &str) {
        if self.state.set_device_eq(key, choice) {
            self.save_state();
            self.device_eq_tick();
        }
    }

    /// What the Equalizer window's pairing rows show.
    pub(crate) fn device_view(&self) -> DeviceView {
        let device = self.device_eq.device.clone().or_else(|| self.output_device_now());
        let kind = device.as_deref().and_then(kind_of);
        let pairs = &self.state.device_eq;
        let own_key = device.as_deref().map(device_key).unwrap_or_default();
        let kind_k = kind.map(kind_key).unwrap_or_default();
        let mut choices = crate::proptabs::song_eq_choices(&self.state);
        choices[0].1 = tr!("Not paired").to_string();
        DeviceView {
            own: pairs.get(&own_key).cloned().unwrap_or_default(),
            of_kind: pairs.get(&kind_k).cloned().unwrap_or_default(),
            in_use: self.state.eq_paired.clone(),
            others: pairs.iter().filter(|(k, _)| **k != own_key && **k != kind_k).map(|(k, c)| (k.clone(), c.clone())).collect(),
            device,
            kind,
            choices,
            mine: self.state.eq_presets.len(),
        }
    }
}

/// The Equalizer window's rows: the output device, its pairing and its kind's, a note, and
/// the other pairings.  Returns a pairing chosen (key, choice; "" unpairs).
pub(crate) fn device_rows(ui: &mut Ui, pal: &Palette, view: &DeviceView, rects: &mut Vec<(String, egui::Rect)>) -> Option<(String, String)> {
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(tr!("Output device"));
        match &view.device {
            Some(d) => ui.label(RichText::new(d).strong()),
            None => ui.label(RichText::new(tr!("Not known yet")).color(pal.secondary)),
        };
    });
    let Some(device) = &view.device else { return None };
    let menu = |ui: &mut Ui, id: &str, current: &str, rects: &mut Vec<(String, egui::Rect)>| -> Option<String> {
        let mut picked = None;
        let r = egui::ComboBox::from_id_salt(("eq-pair", id)).selected_text(choice_text(view, current)).width(170.0).height(380.0).show_ui(ui, |ui| {
            let builtin = 2;
            for (i, (choice, text)) in view.choices.iter().enumerate() {
                if i == builtin {
                    ui.separator();
                    ui.label(RichText::new(tr!("Built-in")).small().color(pal.secondary));
                }
                if view.mine > 0 && i == builtin + realhires::eq::PRESETS.len() {
                    ui.separator();
                    ui.label(RichText::new(tr!("My presets")).small().color(pal.secondary));
                }
                if ui.selectable_label(*choice == current, text).clicked() {
                    picked = Some(choice.clone());
                }
            }
        });
        rects.push((id.to_string(), r.response.rect));
        picked
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(tr!("Preset for this device"));
        if let Some(c) = menu(ui, "device", &view.own, rects) {
            chosen = Some((device_key(device), c));
        }
    });
    if let Some(kind) = view.kind {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("Preset for all {kind}", kind = i18n::tr(kind)));
            if let Some(c) = menu(ui, "kind", &view.of_kind, rects) {
                chosen = Some((kind_key(kind), c));
            }
        });
    }
    let note = if view.in_use.is_empty() {
        tr!("A preset paired here is used whenever this output device plays, from the next launch too. Settings → Playback says whether it also plays songs with an equalizer of their own.")
            .to_string()
    } else if deviceeq::is_kind_key(&view.in_use) {
        tr!(
            "The preset paired with all {kind} is in use. Changes made here last until you close the app or the output device changes; the pairing stays.",
            kind = i18n::tr(deviceeq::key_name(&view.in_use))
        )
    } else {
        tr!("This device's paired preset is in use. Changes made here last until you close the app or the output device changes; the pairing stays.")
            .to_string()
    };
    ui.add(egui::Label::new(RichText::new(note).small().color(pal.secondary)).wrap());
    if !view.others.is_empty() {
        egui::CollapsingHeader::new(tr!("Other paired devices ({n})", n = view.others.len())).id_salt("eq-other-pairings").show(ui, |ui| {
            for (key, choice) in &view.others {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{} · {}", key_text(key), choice_text(view, choice)));
                    let b = ui.small_button(tr!("Remove"));
                    rects.push((format!("remove:{key}"), b.rect));
                    if b.clicked() {
                        chosen = Some((key.clone(), String::new()));
                    }
                });
            }
        });
    }
    chosen
}
