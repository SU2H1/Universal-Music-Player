//! Playback info's controls, and ReplayGain, resampling, the output format and dither
//! in the egui player (2.5, `docs/player-spec.md` "7. Playback info: choose the
//! equalizer, gapless and the output device" and "8. ReplayGain, dithering and
//! resampling").  The Tk app's side is `realhires/player_audio.py`.
//!
//! * `AudioState` (`Player::audio`): the measured loudness of the library (read from
//!   the table `loudness` of `library.sqlite` at start), shared with the engine's
//!   decoder thread through `LoudnessBook`, and the loudness job's state.
//! * The settings: `apply_audio_settings()` hands `replaygain`, `replaygain_preamp_db`,
//!   `replaygain_prevent_clipping`, `resampler_quality`, `resample_to`, `output_format`
//!   and `dither` to the engine; `audio_settings_changed()` follows a change;
//!   `change_settings()` changes settings from a control (saved and applied at once).
//! * The loudness job (`measure_loudness()`): only while `replaygain` is not "Off",
//!   after every library update and when the setting is turned on; a thread calls
//!   `replaygain::run_measurement()`, which lets FFmpeg measure one song at a time
//!   below normal priority (songs whose tags hold a gain are only noted).  Its
//!   progress is the least important text of the sidebar's status.
//! * The Output section of the Playback info window: `output_rows()` gives its rows,
//!   `control()` draws the control of a row (a menu, a switch or a slider with a note
//!   under it) and returns what was chosen, and `Player::info_action()` does it.  A
//!   control that cannot apply is disabled and its note says why.  The row "DSP" of
//!   item 11 is one more `Control` with a button in `control()`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use egui::RichText;
use realhires::i18n::{self, tr_text};
use realhires::playerstate::PlayerState;
use realhires::replaygain::{self, LoudnessStore, Measured};
use realhires::settings::Settings;
use realhires::{audioout, dither, eq, tr};

use crate::audio::OutputInfo;
use crate::look::Palette;
use crate::player::{engine_gain, Player};

/// What the engine's decoder thread reads: every measured song, and which songs make
/// up each album (published by the window whenever the library changes).
#[derive(Default)]
pub struct LoudnessBook {
    pub songs: HashMap<String, Measured>,
    album_of: HashMap<String, usize>,
    albums: Vec<Vec<String>>,
    /// an album's loudness, worked out once per change of `songs`
    cache: HashMap<usize, Option<Measured>>,
}

impl LoudnessBook {
    /// (the song's measured loudness, its album's).
    pub fn lookup(&mut self, path: &str) -> (Option<Measured>, Option<Measured>) {
        let song = self.songs.get(path).copied();
        let Some(i) = self.album_of.get(path).copied() else { return (song, song) };
        if let Some(hit) = self.cache.get(&i) {
            return (song, *hit);
        }
        let measured: Vec<Measured> = self.albums[i].iter().filter_map(|p| self.songs.get(p).copied()).collect();
        let album = replaygain::album_measured(&measured);
        self.cache.insert(i, album);
        (song, album)
    }
}

pub enum LoudMsg {
    Progress(usize, usize, String, Option<Measured>),
    Done(Option<(usize, usize, usize)>),
}

/// The player's side of ReplayGain's measurements.
pub struct AudioState {
    pub book: Arc<Mutex<LoudnessBook>>,
    pub rx: Option<Receiver<LoudMsg>>,
    pub stop: Arc<AtomicBool>,
    pub progress: Option<(usize, usize)>,
    /// (measured, tagged, failed) of the last run
    pub last: Option<(usize, usize, usize)>,
    pub again: bool,
    /// the library generation whose albums the book holds
    lib_gen: Option<u64>,
    /// where the Playback info window drew its controls (for the tests)
    pub rects: Vec<(Control, egui::Rect)>,
}

impl Default for AudioState {
    fn default() -> Self {
        AudioState {
            book: Default::default(),
            rx: None,
            stop: Arc::new(AtomicBool::new(false)),
            progress: None,
            last: None,
            again: false,
            lib_gen: None,
            rects: vec![],
        }
    }
}

/// The rows of Playback info's Output section that are controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Device,
    OutputFormat,
    Dither,
    Quality,
    ReplayGain,
    Volume,
    Equalizer,
    Gapless,
}

/// What a control was used for.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Device(String),
    /// "off", "builtin:<name>", "mine:<name>" or "open" (the Equalizer window)
    Equalizer(String),
    Gapless(bool),
    Volume(f64),
    /// a setting with choices (`replaygain`, `resampler_quality`, `resample_to`, `output_format`, `dither`)
    Setting(&'static str, String),
}

/// Which control the row with this (translated) label is.
pub fn control_of(label: &str) -> Option<Control> {
    [
        (tr!("Device"), Control::Device),
        (tr!("Output format"), Control::OutputFormat),
        (tr!("Dither"), Control::Dither),
        (tr!("Resampling quality"), Control::Quality),
        (tr!("ReplayGain"), Control::ReplayGain),
        (tr!("Volume"), Control::Volume),
        (tr!("Equalizer"), Control::Equalizer),
        (tr!("Gapless"), Control::Gapless),
    ]
    .into_iter()
    .find(|(l, _)| *l == label)
    .map(|(_, c)| c)
}

fn with_note(value: &str, note: &str) -> String {
    if note.is_empty() {
        value.to_string()
    } else {
        tr!("{value}. {note}", value = value, note = tr_text(note))
    }
}

/// The rows of Playback info's Output section (label, text).  Most of them are also
/// controls; the text is what Copy copies and what the control's note says.
pub fn output_rows(out: Option<&OutputInfo>, state: &PlayerState, cfg: &Settings) -> Vec<(&'static str, String)> {
    let bit_perfect = cfg.bit_perfect;
    let gain = engine_gain(state, bit_perfect);
    let (fmt_ok, fmt_why) = audioout::format_control(bit_perfect);
    let (dither_ok, dither_why) = audioout::dither_control(&cfg.output_format, bit_perfect);
    let (vol_ok, vol_why) = audioout::volume_control(bit_perfect);
    let fmt_note = if !fmt_ok { fmt_why.to_string() } else { out.map(|o| o.format_note.clone()).unwrap_or_default() };
    let volume = if gain <= 0.0 { tr!("Muted").to_string() } else { crate::eqwin::db(20.0 * (gain as f64).log10()) };
    vec![
        // the null and test outputs' names and the sample formats are the engine's English words
        (tr!("Device"), out.map(|o| i18n::tr(&o.device).to_string()).unwrap_or_else(|| tr!("Not open yet").into())),
        (
            tr!("Output"),
            match out {
                Some(o) => tr!(
                    "{rate}, {format}, {channels}",
                    rate = crate::eqwin::khz(o.rate as i64),
                    format = tr_text(&o.format),
                    channels = crate::eqwin::channels_lower(o.channels as i64)
                ),
                None => "—".into(),
            },
        ),
        (tr!("Output format"), with_note(i18n::tr(&cfg.output_format), &fmt_note)),
        (tr!("Dither"), with_note(i18n::tr(&cfg.dither), if dither_ok { "" } else { dither_why })),
        // `bitperfect::status()`'s English text, translated when shown
        (
            tr!("Bit-perfect"),
            tr_text(&match out {
                Some(o) => o.bit_perfect.clone(),
                None => realhires::bitperfect::status(None, None, realhires::bitperfect::Access::Direct, "", bit_perfect),
            }),
        ),
        (tr!("Resampling"), out.map(|o| tr_text(&o.resampling)).unwrap_or_else(|| "—".into())),
        (tr!("Resampling quality"), i18n::tr(&cfg.resampler_quality).to_string()),
        (
            tr!("ReplayGain"),
            tr_text(&match out {
                Some(o) => o.replaygain.clone(),
                None => replaygain::row_text(&cfg.replaygain, None, false),
            }),
        ),
        (tr!("Volume"), with_note(&volume, if vol_ok { "" } else { vol_why })),
        // 2.3: the equalizer is heard with bit-perfect playback too
        (tr!("Equalizer"), crate::eqwin::eq_summary(state)),
        (tr!("Gapless"), if cfg.gapless { tr!("On").into() } else { tr!("Off").into() }),
    ]
}

/// The Equalizer menu: (what it does, the text shown): Off, the built-in presets, the
/// user's own, Custom while the equalizer is one, and Open Equalizer….
pub fn eq_choices(state: &PlayerState) -> Vec<(String, String)> {
    let mut out = vec![("off".to_string(), tr!("Off").to_string())];
    out.extend(eq::PRESETS.iter().map(|(n, _)| (format!("builtin:{n}"), i18n::tr(n).to_string())));
    out.extend(state.eq_presets.iter().map(|p| (format!("mine:{}", p.name), p.name.clone())));
    if eq_choice(state) == "custom" {
        out.push(("custom".into(), i18n::tr(eq::CUSTOM).to_string()));
    }
    out.push(("open".into(), tr!("Open Equalizer…").to_string()));
    out
}

/// Which entry of `eq_choices()` the equalizer is now.
pub fn eq_choice(state: &PlayerState) -> String {
    let e = &state.eq;
    if !e.enabled {
        return "off".into();
    }
    let mine = state.matching_eq_preset();
    if !mine.is_empty() {
        return format!("mine:{mine}");
    }
    let name = eq::preset_name(&e.gains);
    let own_bands = e.parametric_enabled && e.bands.iter().any(|b| b.on);
    if eq::PRESETS.iter().any(|(n, _)| *n == name) && e.graphic_enabled && !own_bands {
        format!("builtin:{name}")
    } else {
        "custom".into()
    }
}

/// The note under a control: the part of the row's text after the value shown in it.
fn note_after(text: &str, shown: &str) -> String {
    match text.strip_prefix(shown) {
        Some(rest) => rest.trim_start_matches(['.', '。', ' ']).to_string(),
        None => text.to_string(),
    }
}

/// Draw the control of the Output row `label` (None: the row is text).  Returns what
/// the user chose; the caller does it once the window is drawn (`Player::info_action`).
pub fn control(p: &Player, ui: &mut egui::Ui, pal: &Palette, label: &str, text: &str) -> Option<(Control, egui::Rect, Option<Action>)> {
    let kind = control_of(label)?;
    let cfg = &p.scanner.cfg;
    let bit_perfect = cfg.bit_perfect;
    let mut action = None;
    let (ok, why) = match kind {
        Control::Volume => audioout::volume_control(bit_perfect),
        Control::OutputFormat => audioout::format_control(bit_perfect),
        Control::Dither => audioout::dither_control(&cfg.output_format, bit_perfect),
        _ => (true, ""),
    };
    let inner = ui.vertical(|ui| {
        let mut note = String::new();
        let mut menu = |ui: &mut egui::Ui, id: &str, current: &str, choices: &[(String, String)]| -> Option<String> {
            let shown = choices.iter().find(|(v, _)| v == current).map(|(_, s)| s.clone()).unwrap_or_else(|| current.to_string());
            let mut chosen = None;
            ui.add_enabled_ui(ok, |ui| {
                egui::ComboBox::from_id_salt(("playback-info", id)).selected_text(shown.clone()).width(190.0).show_ui(ui, |ui| {
                    for (value, text) in choices {
                        if ui.selectable_label(value == current, text).clicked() {
                            chosen = Some(value.clone());
                        }
                    }
                });
            });
            note = if ok { note_after(text, &shown) } else { tr_text(why) };
            chosen
        };
        let setting = |name: &str| -> Vec<(String, String)> {
            Settings::field_info()
                .into_iter()
                .find(|f| f.name == name)
                .map(|f| f.choices.iter().map(|c| (c.to_string(), i18n::tr(c).to_string())).collect())
                .unwrap_or_default()
        };
        match kind {
            Control::Device => {
                let mut names = p.scanner.choices.get("output_device").cloned().unwrap_or_else(|| vec![String::new()]);
                if !names.contains(&cfg.output_device) {
                    names.push(cfg.output_device.clone());
                }
                let choices: Vec<(String, String)> =
                    names.into_iter().map(|n| (n.clone(), if n.is_empty() { tr!("System default").to_string() } else { n })).collect();
                action = menu(ui, "device", &cfg.output_device, &choices).map(Action::Device);
            }
            Control::OutputFormat => {
                action = menu(ui, "format", &cfg.output_format, &setting("output_format")).map(|v| Action::Setting("output_format", v));
            }
            Control::Dither => {
                action = menu(ui, "dither", dither::clean_mode(&cfg.dither), &setting("dither")).map(|v| Action::Setting("dither", v));
            }
            Control::Quality => {
                action = menu(ui, "quality", audioout::clean_quality(&cfg.resampler_quality), &setting("resampler_quality"))
                    .map(|v| Action::Setting("resampler_quality", v));
            }
            Control::ReplayGain => {
                action = menu(ui, "replaygain", replaygain::clean_mode(&cfg.replaygain), &setting("replaygain"))
                    .map(|v| Action::Setting("replaygain", v));
            }
            Control::Equalizer => {
                action = menu(ui, "equalizer", &eq_choice(&p.state), &eq_choices(&p.state)).map(Action::Equalizer);
            }
            Control::Gapless => {
                let mut on = cfg.gapless;
                let text = if on { tr!("On") } else { tr!("Off") };
                if ui.checkbox(&mut on, text).changed() {
                    action = Some(Action::Gapless(on));
                }
            }
            Control::Volume => {
                let mut v = if bit_perfect { 1.0 } else { p.state.volume };
                ui.spacing_mut().slider_width = 170.0;
                let r = ui.add_enabled(ok, egui::Slider::new(&mut v, 0.0..=1.0).show_value(false));
                if r.changed() {
                    action = Some(Action::Volume(v));
                }
                note = if ok { text.to_string() } else { tr_text(why) };
            }
        }
        if !note.is_empty() {
            ui.add(egui::Label::new(RichText::new(note).small().color(pal.secondary)).wrap());
        }
    });
    Some((kind, inner.response.rect, action))
}

impl Player {
    // ------------------------------------------------------------ the settings ---

    /// At start: the measurements kept in the library, the engine's source for them,
    /// and the settings.
    pub fn init_audio(&mut self) {
        if let Ok(store) = LoudnessStore::open(None) {
            self.audio.book.lock().unwrap().songs = store.all();
        }
        let book = self.audio.book.clone();
        self.engine.set_loudness_source(Some(Arc::new(move |path: &str| book.lock().unwrap().lookup(path))));
        let cfg = self.scanner.cfg.clone();
        self.apply_audio_settings(&cfg);
    }

    pub fn apply_audio_settings(&mut self, cfg: &Settings) {
        self.engine.set_replaygain(&cfg.replaygain, cfg.replaygain_preamp_db, cfg.replaygain_prevent_clipping);
        self.engine.set_resampling(&cfg.resampler_quality, &cfg.resample_to);
        self.engine.set_output_format(&cfg.output_format);
        self.engine.set_dither(&cfg.dither);
    }

    /// The settings were changed (in Settings, or by a control of Playback info).
    pub fn audio_settings_changed(&mut self, old: &Settings, new: &Settings) {
        let same = old.replaygain == new.replaygain
            && old.replaygain_preamp_db == new.replaygain_preamp_db
            && old.replaygain_prevent_clipping == new.replaygain_prevent_clipping
            && old.resampler_quality == new.resampler_quality
            && old.resample_to == new.resample_to
            && old.output_format == new.output_format
            && old.dither == new.dither;
        if !same {
            self.apply_audio_settings(new);
        }
        if old.replaygain != new.replaygain {
            if new.replaygain == replaygain::OFF {
                self.stop_loudness();
            } else if old.replaygain == replaygain::OFF {
                self.measure_loudness(false);
            }
        }
    }

    /// Change settings as the Settings page does, at once: saved, the page's draft
    /// follows, and the engine gets them.
    pub fn change_settings(&mut self, change: impl Fn(&mut Settings)) {
        let old = self.scanner.cfg.clone();
        let mut new = old.clone();
        change(&mut new);
        if new == old {
            return;
        }
        self.scanner.apply_settings(new.clone());
        if let Some(draft) = self.settings_draft_mut() {
            change(draft);
        }
        if new.gapless != old.gapless {
            self.engine.set_gapless(new.gapless);
        }
        if new.output_device != old.output_device {
            self.engine.set_device(&new.output_device);
        }
        self.audio_settings_changed(&old, &new);
    }

    /// A control of the Playback info window was used.
    pub fn info_action(&mut self, action: Action) {
        match action {
            Action::Device(name) => self.change_settings(|s| s.output_device = name.clone()),
            Action::Gapless(on) => self.change_settings(|s| s.gapless = on),
            Action::Volume(v) => self.set_volume(v),
            Action::Setting(name, value) => {
                let allowed = Settings::field_info().into_iter().find(|f| f.name == name).is_some_and(|f| f.choices.contains(&value.as_str()));
                if !allowed {
                    return;
                }
                self.change_settings(|s| match name {
                    "replaygain" => s.replaygain = value.clone(),
                    "resampler_quality" => s.resampler_quality = value.clone(),
                    "resample_to" => s.resample_to = value.clone(),
                    "output_format" => s.output_format = value.clone(),
                    "dither" => s.dither = value.clone(),
                    _ => {}
                });
            }
            Action::Equalizer(what) => self.choose_eq(&what),
        }
    }

    /// An entry of the Equalizer menu was chosen: heard and saved at once.
    pub fn choose_eq(&mut self, what: &str) {
        if what == "open" {
            self.eq_open = true;
            return;
        }
        let mut st = self.state.eq.clone();
        if what == "off" {
            st.enabled = false;
        } else if let Some(name) = what.strip_prefix("builtin:") {
            if !eq::PRESETS.iter().any(|(n, _)| *n == name) {
                return;
            }
            st.apply_preset(name);
            st.enabled = true;
            st.graphic_enabled = true;
            st.parametric_enabled = false; // the preset is what is heard, not the user's own bands too
        } else if let Some(name) = what.strip_prefix("mine:") {
            let Some(p) = self.state.eq_presets.iter().find(|p| p.name == name) else { return };
            st = p.eq.clone();
            st.enabled = true;
        } else {
            return;
        }
        self.state.eq = st;
        self.set_eq();
        self.save_state();
    }

    // -------------------------------------------------------- the loudness job ---

    pub fn loudness_busy(&self) -> bool {
        self.audio.rx.is_some()
    }

    /// Measure the songs that need it in a thread (only while ReplayGain is on, or by
    /// hand with `force`).  False when it did not start.
    pub fn measure_loudness(&mut self, force: bool) -> bool {
        if !force && self.scanner.cfg.replaygain == replaygain::OFF {
            return false;
        }
        if self.loudness_busy() {
            self.audio.again = true;
            return false;
        }
        if self.lib.tracks.is_empty() || self.lib_progress.is_some() {
            return false;
        }
        let tracks = self.lib.tracks.clone();
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.audio.stop = stop.clone();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("loudness".into()).spawn(move || {
            let res = LoudnessStore::open(None).ok().map(|store| {
                let p = tx.clone();
                let c = ctx.clone();
                replaygain::run_measurement(
                    &tracks,
                    &store,
                    Some(&stop),
                    &mut |i, n, path, m| {
                        let _ = p.send(LoudMsg::Progress(i, n, path.to_string(), m.copied()));
                        c.request_repaint();
                    },
                    replaygain::PAUSE,
                    &replaygain::measure,
                    &replaygain::read_tags,
                )
            });
            let _ = tx.send(LoudMsg::Done(res));
            ctx.request_repaint();
        });
        if spawned.is_err() {
            return false;
        }
        self.audio.again = false;
        self.audio.rx = Some(rx);
        self.audio.progress = Some((0, 0));
        true
    }

    pub fn stop_loudness(&mut self) {
        self.audio.stop.store(true, Ordering::Relaxed);
    }

    /// Every frame: the job's results and progress, and the library's albums for the engine.
    pub fn poll_loudness(&mut self) {
        if self.audio.lib_gen != Some(self.lib.gen) {
            self.audio.lib_gen = Some(self.lib.gen);
            let mut book = self.audio.book.lock().unwrap();
            book.albums = self.lib.albums.iter().map(|a| a.tracks.iter().map(|t| t.path.clone()).collect()).collect();
            book.album_of = book.albums.iter().enumerate().flat_map(|(i, a)| a.iter().map(move |p| (p.clone(), i))).collect();
            book.cache.clear();
        }
        let mut done = None;
        if let Some(rx) = &self.audio.rx {
            while let Ok(m) = rx.try_recv() {
                match m {
                    LoudMsg::Progress(i, n, path, measured) => {
                        self.audio.progress = Some((i, n));
                        if let Some(m) = measured {
                            let mut book = self.audio.book.lock().unwrap();
                            book.songs.insert(path, m);
                            book.cache.clear();
                        }
                    }
                    LoudMsg::Done(res) => done = Some(res),
                }
            }
        }
        if let Some(res) = done {
            self.audio.rx = None;
            self.audio.progress = None;
            self.audio.last = res;
            if std::mem::take(&mut self.audio.again) {
                self.measure_loudness(false);
            }
        }
    }

    /// The sidebar's status while the job runs (the least important of its texts).
    pub fn loudness_status_line(&self) -> Option<String> {
        match self.audio.progress {
            Some((i, n)) if i < n => Some(tr!(
                "Measuring loudness: {done} of {total} songs",
                done = realhires::stats::thousands(i as i64),
                total = realhires::stats::thousands(n as i64)
            )),
            _ => None,
        }
    }
}
