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
use realhires::bitperfect::Format;
use realhires::i18n::{self, tr_text};
use realhires::playerstate::PlayerState;
use realhires::replaygain::{self, LoudnessStore, Measured};
use realhires::settings::Settings;
use realhires::musiclib::Track;
use realhires::verdict::Verdict;
use realhires::{audioout, dither, eq, fidelity, tr};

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
    /// 2.5: the DSP chain ("3 active" and DSP Manager…)
    Dsp,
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
    /// 2.5: DSP Manager… (the DSP chain's row)
    OpenDsp,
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
        (tr!("DSP"), Control::Dsp),
        (tr!("Gapless"), Control::Gapless),
    ]
    .into_iter()
    .find(|(l, _)| *l == label)
    .map(|(_, c)| c)
}

/// Whether the Dither control applies, and why not: it follows the format the device was
/// opened with (`out`; a device without a float format gets integers, which are dithered),
/// and while none is open the format `output_format` asks for (`audioout::dither_control`).
fn dither_control(out: Option<&OutputInfo>, cfg: &Settings) -> (bool, &'static str) {
    audioout::dither_control(&cfg.output_format, cfg.bit_perfect, out.map(|o| o.sample_format))
}

fn with_note(value: &str, note: &str) -> String {
    if note.is_empty() {
        value.to_string()
    } else {
        tr!("{value}. {note}", value = value, note = tr_text(note))
    }
}

/// The device the sound goes to, and (2.50.2) that the one chosen in Settings isn't connected.
fn device_text(o: &OutputInfo) -> String {
    let device = i18n::tr(&o.device);
    if o.missing.is_empty() {
        return device.to_string();
    }
    let note = tr!("{device} isn't connected.", device = &o.missing);
    tr!("{value}. {note}", value = device, note = note)
}

/// 2.34.1: with bit-perfect playback, when the device takes the song's integers only in wider
/// words (a 16-bit song in 32-bit words, as the FiiO BTR7's driver does): they reach it
/// unchanged, padded with zeros, and the device's own display shows the wider words.
pub fn padded_note(o: &OutputInfo) -> Option<String> {
    let size = o.sample_format.container_bits();
    (o.song_bits > 0 && o.sample_format != Format::F32 && size > o.song_bits && o.bit_perfect.starts_with("Yes")).then(|| {
        tr!(
            "The device takes {bits}-bit samples only in {size}-bit words, so they reach it unchanged with the extra bits set to zero, and its own display may show {size}-bit.",
            bits = o.song_bits,
            size = size
        )
    })
}

/// The rows of Playback info's Output section (label, text).  Most of them are also
/// controls; the text is what Copy copies and what the control's note says.
pub fn output_rows(out: Option<&OutputInfo>, state: &PlayerState, cfg: &Settings) -> Vec<(&'static str, String)> {
    let bit_perfect = cfg.bit_perfect;
    let gain = engine_gain(state, bit_perfect);
    let (fmt_ok, fmt_why) = audioout::format_control(bit_perfect);
    let (dither_ok, dither_why) = dither_control(out, cfg);
    let (vol_ok, vol_why) = audioout::volume_control(bit_perfect);
    // the note says what the device was opened with: shown whenever it is open (as the Tk app does)
    let fmt_note = if !fmt_ok { fmt_why.to_string() } else { out.map(|o| o.format_note.clone()).unwrap_or_default() };
    let volume = if gain <= 0.0 { tr!("Muted").to_string() } else { crate::eqwin::db(20.0 * (gain as f64).log10()) };
    vec![
        // the null and test outputs' names and the sample formats are the engine's English words
        (tr!("Device"), out.map(device_text).unwrap_or_else(|| tr!("Not open yet").into())),
        (
            tr!("Output"),
            match out {
                Some(o) => {
                    let line = tr!(
                        "{rate}, {format}, {channels}",
                        rate = crate::eqwin::khz(o.rate as i64),
                        format = tr_text(&o.format),
                        channels = crate::eqwin::channels_lower(o.channels as i64)
                    );
                    match padded_note(o) {
                        Some(note) => tr!("{value}. {note}", value = line, note = note),
                        None => line,
                    }
                }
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
        // 2.6 (1e): and says so when the song playing has an equalizer of its own
        (tr!("Equalizer"), {
            let own = out.map(|o| state.song_eq_heard(&o.path)).unwrap_or("");
            match crate::eqwin::song_eq_note(own) {
                // 2.14 (item 7): the output device's paired preset plays every song
                _ if state.songs_own_silenced() => tr!(
                    "{value}. {note}",
                    value = crate::eqwin::eq_summary(state),
                    note = tr!("Paired with the output device: every song plays with it.")
                ),
                note if note.is_empty() => crate::eqwin::eq_summary(state),
                note => tr!("{value}. {note}", value = crate::eqwin::eq_summary(state), note = note),
            }
        }),
        // 2.5: the DSP chain, after the equalizer as it is heard
        (tr!("DSP"), crate::dspwin::row_text(&state.dsp, out.map(|o| o.dsp_error.as_str()).unwrap_or(""))),
        (tr!("Gapless"), if cfg.gapless { tr!("On").into() } else { tr!("Off").into() }),
    ]
}

/// 2.15 (item 14): the path the song playing takes (`fidelity::Facts`), from what the engine
/// knows of it plus the volume, the song's format and its Quality Check verdict; 2.28: and the
/// DSP score's measurement of its equalizer, DSP chain and VST plugins (`measured`, when done).
pub fn path_facts(
    out: Option<&OutputInfo>,
    t: &Track,
    state: &PlayerState,
    cfg: &Settings,
    verdict: Option<Verdict>,
    measured: Option<&fidelity::Measured>,
) -> Result<fidelity::Facts, &'static str> {
    let Some(o) = out else { return Err(fidelity::NOT_PLAYING) };
    if o.facts.network {
        return Err(fidelity::NETWORK);
    }
    let mut f = o.facts.clone();
    // the volume as the slider shows it (the engine's gain is its square); full with bit-perfect playback
    f.volume = if state.muted {
        0.0
    } else if cfg.bit_perfect {
        1.0
    } else {
        state.volume.clamp(0.0, 1.0)
    };
    let same_song = !o.path.is_empty() && o.path == t.path;
    if same_song {
        f.codec = t.codec.to_uppercase();
        f.verdict = verdict;
    }
    if fidelity::stages_of(&f).is_some() {
        f.measured = measured.cloned();
    }
    if !f.playing {
        return Err(fidelity::NOT_PLAYING);
    }
    Ok(f)
}

/// 2.15 (item 14): the fidelity score of the song playing (`fidelity::fidelity()`) on the path
/// `path_facts()` gives: "92 · High quality" and, on a line each, the sentences of the points
/// taken off.
pub fn fidelity_score(
    out: Option<&OutputInfo>,
    t: &Track,
    state: &PlayerState,
    cfg: &Settings,
    verdict: Option<Verdict>,
    measured: Option<&fidelity::Measured>,
) -> Result<fidelity::Score, &'static str> {
    let f = path_facts(out, t, state, cfg, verdict, measured)?;
    fidelity::fidelity(&f).ok_or(fidelity::NOT_PLAYING)
}

/// The Fidelity row's text (what Copy copies, translated).
pub fn fidelity_text(
    out: Option<&OutputInfo>,
    t: &Track,
    state: &PlayerState,
    cfg: &Settings,
    verdict: Option<Verdict>,
    measured: Option<&fidelity::Measured>,
) -> String {
    match fidelity_score(out, t, state, cfg, verdict, measured) {
        Ok(s) => {
            let mut text = s.headline(i18n::tr(s.word));
            for line in &s.lines {
                text.push('\n');
                text.push_str(&tr_text(line));
            }
            text
        }
        Err(why) => i18n::tr(why).to_string(),
    }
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

/// Which entry of `eq_choices()` the equalizer is now: the preset the Equalizer window's
/// Preset menu shows (`eqwin::preset_label()`), so both say the same (2.34.1).
pub fn eq_choice(state: &PlayerState) -> String {
    let e = &state.eq;
    if !e.enabled {
        return "off".into();
    }
    let mine = state.matching_eq_preset();
    if !mine.is_empty() {
        return format!("mine:{mine}");
    }
    if e.preset != eq::CUSTOM && eq::PRESETS.iter().any(|(n, _)| *n == e.preset) {
        format!("builtin:{}", e.preset)
    } else {
        "custom".into()
    }
}

/// The note under a control: nothing when the row's text is the value shown in it, the
/// part after the value when the text is "value. note", else the whole text.
fn note_after(text: &str, shown: &str) -> String {
    if text == shown {
        return String::new();
    }
    for sep in [". ", "。"] {
        if let Some(rest) = text.strip_prefix(shown).and_then(|r| r.strip_prefix(sep)) {
            return rest.to_string();
        }
    }
    text.to_string()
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
        Control::Dither => dither_control(p.engine.info().as_ref(), cfg),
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
            Control::Dsp => {
                // the summary, and the button that opens the DSP Manager; the note: why FFmpeg refused the chain
                ui.horizontal(|ui| {
                    ui.label(p.dsp_summary());
                    if ui.button(tr!("DSP Manager…")).clicked() {
                        action = Some(Action::OpenDsp);
                    }
                });
                note = if p.engine.dsp_error().is_empty() { String::new() } else { tr_text(realhires::dspchain::REFUSED) };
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
            Action::OpenDsp => self.open_dsp(),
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
            realhires::background_thread();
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

    /// 2.30 (issue #13 1bs): the loudness the library keeps, read again (another computer's
    /// was taken in), so the songs it measured play at their gain at once.
    pub fn reload_loudness(&mut self) {
        if let Ok(store) = LoudnessStore::open(None) {
            let mut book = self.audio.book.lock().unwrap();
            book.songs = store.all();
            book.cache.clear();
        }
    }

    pub fn stop_loudness(&mut self) {
        self.audio.stop.store(true, Ordering::Relaxed);
    }

    /// Every frame: the job's results and progress, and the library's albums for the engine.
    /// 2.5: files were renamed (Tag Tools): their measured loudness follows them to the new
    /// paths (the table in library.sqlite followed already).
    pub fn loudness_renamed(&mut self, pairs: &[(String, String)]) {
        let mut book = self.audio.book.lock().unwrap();
        for (old, new) in pairs {
            if let Some(m) = book.songs.remove(old) {
                book.songs.insert(new.clone(), m);
                book.cache.clear();
            }
        }
    }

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
            loop {
                match rx.try_recv() {
                    Ok(LoudMsg::Progress(i, n, path, measured)) => {
                        self.audio.progress = Some((i, n));
                        if let Some(m) = measured {
                            let mut book = self.audio.book.lock().unwrap();
                            book.songs.insert(path, m);
                            book.cache.clear();
                        }
                    }
                    Ok(LoudMsg::Done(res)) => done = Some(res),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        // 2.28: the job ended without saying so (its thread failed): it no
                        // longer counts as running, so the status line cannot stand still
                        if done.is_none() {
                            realhires::applog::error("loudness", "The loudness measurement ended unexpectedly.");
                            done = Some(None);
                        }
                        break;
                    }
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

#[cfg(test)]
mod tests {
    //! Playback info's controls and ReplayGain in the egui player, as
    //! `tests/test_audio_gui_25.py` checks them in the Tk one: the Output rows are
    //! controls that act at once and are saved, the ones that cannot apply are disabled
    //! and say why, ReplayGain is heard from tags and from the player's own
    //! measurements, the loudness job runs only while ReplayGain is on, shows its
    //! progress and never changes a file, and Japanese.  At 1024 x 740.
    use super::*;
    use crate::player::Page;
    use egui::{pos2, vec2, Rect};
    use realhires::bitperfect::Format;
    use realhires::{musiclib, playerstate};
    use std::time::{Duration, Instant};

    const WIDTH: f32 = 1024.0;
    const HEIGHT: f32 = 740.0;

    /// A stereo FLAC of noise (16-bit, 44.1 kHz) with these tags.
    fn flac(dir: &std::path::Path, n: usize, title: &str, level: f64, tags: &[&str]) -> String {
        let out = dir.join(format!("{n:02} {title}.flac"));
        let mut cmd = std::process::Command::new(realhires::probe::tool("ffmpeg"));
        cmd.args(["-v", "error", "-y", "-f", "lavfi", "-i"]).arg(format!("anoisesrc=r=44100:a={level}:d=6:seed={n}"));
        for t in [format!("title={title}"), "artist=Invented Band".into(), "album=Levels".into(), format!("track={n}")] {
            cmd.args(["-metadata", &t]);
        }
        for t in tags {
            cmd.args(["-metadata", t]);
        }
        assert!(cmd.args(["-ac", "2", "-c:a", "flac", "-sample_fmt", "s16"]).arg(&out).status().unwrap().success());
        realhires::paths::abspath(&out.to_string_lossy())
    }

    fn frame_with(ctx: &egui::Context, p: &mut Player, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), Rect::from_min_size(t.pos, t.galley.size()))),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(WIDTH, HEIGHT))), events, ..Default::default() };
        let output = ctx.run_ui(input, |ui| p.ui(ui));
        let mut out = vec![];
        output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    fn shapes(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
        for _ in 0..3 {
            frame_with(ctx, p, vec![]);
        }
        frame_with(ctx, p, vec![])
    }

    /// Frames until the Playback info window stands still (its grid finds its column
    /// widths over a few frames, and the wrapped texts move the rows below them).
    fn settle(ctx: &egui::Context, p: &mut Player) {
        let mut same = 0;
        for _ in 0..200 {
            let before = p.audio.rects.clone();
            frame_with(ctx, p, vec![]);
            same = if p.audio.rects == before { same + 1 } else { 0 };
            if same >= 6 {
                return;
            }
        }
        panic!("the Playback info window never stood still: {:?}", p.audio.rects);
    }

    fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
        frame_with(ctx, p, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let e = egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame_with(ctx, p, vec![e]);
        }
        frame_with(ctx, p, vec![egui::Event::PointerMoved(pos2(5.0, HEIGHT - 5.0))]);
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, mut seen: impl FnMut(&Player), done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
            frame_with(ctx, p, vec![]);
            seen(p);
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn has(t: &[(String, Rect)], s: &str) -> bool {
        t.iter().any(|(x, _)| x == s)
    }

    /// The Output section's rows, as the window shows and copies them.
    fn rows(p: &Player) -> Vec<(&'static str, String)> {
        output_rows(p.engine.info().as_ref(), &p.state, &p.scanner.cfg)
    }

    fn row(p: &Player, label: &str) -> String {
        rows(p).into_iter().find(|(k, _)| *k == label).unwrap_or_else(|| panic!("no row {label}")).1
    }

    fn gain_row(p: &Player) -> String {
        p.engine.info().map(|i| i.replaygain).unwrap_or_default()
    }

    fn bytes(path: &str) -> Vec<u8> {
        std::fs::read(path).unwrap()
    }

    #[test]
    fn dither_follows_the_format_the_device_was_opened_with() {
        // review of 2.5: the default "32-bit float" on a device that has only integers (an ALSA
        // hw device): the engine dithers for it, so the Dither control applies and says nothing
        i18n::set_thread_language("en");
        let cfg = Settings::default();
        assert_eq!((cfg.output_format.as_str(), cfg.dither.as_str()), ("32-bit float", "TPDF"));
        let state = PlayerState::default();
        let text = |out: Option<&OutputInfo>, label: &str| -> String {
            output_rows(out, &state, &cfg).into_iter().find(|(k, _)| *k == label).unwrap().1
        };
        let off = format!("TPDF. {}", audioout::DITHER_OFF);
        assert_eq!(text(None, "Dither"), off, "nothing open yet: the setting counts");
        assert_eq!(dither_control(None, &cfg), (false, audioout::DITHER_OFF));
        let float = OutputInfo { rate: 44_100, sample_format: Format::F32, ..Default::default() };
        assert_eq!(text(Some(&float), "Dither"), off);
        let note = audioout::format_note(Format::F32, Format::I16);
        let ints = OutputInfo { rate: 44_100, sample_format: Format::I16, format_note: note.clone(), ..Default::default() };
        assert_eq!(text(Some(&ints), "Dither"), "TPDF");
        assert_eq!(dither_control(Some(&ints), &cfg), (true, ""));
        assert_eq!(text(Some(&ints), "Output format"), format!("32-bit float. {note}"));
        // a 16-bit setting on a device that has only float: nothing is dithered
        let mut sixteen = cfg.clone();
        sixteen.output_format = "16-bit".into();
        assert_eq!(dither_control(Some(&float), &sixteen), (false, audioout::DITHER_OFF));
        assert_eq!(dither_control(None, &sixteen), (true, ""));
        sixteen.bit_perfect = true;
        assert_eq!(dither_control(Some(&float), &sixteen), (true, ""));
    }

    /// 2.34.1 (the user: "playback info's equaliser and equaliser displaying different
    /// things"): the Equalizer row's menu and text name the preset the Equalizer window's
    /// Preset menu shows, also with parametric bands on and for the user's own presets.
    #[test]
    fn the_equalizer_row_names_the_preset_the_window_shows() {
        i18n::set_thread_language("English");
        let mut state = PlayerState::default();
        state.eq.enabled = true;
        state.eq.graphic_enabled = true;
        state.eq.apply_preset("Flat");
        state.eq.parametric_enabled = true;
        state.eq.bands = vec![eq::Band { gain: 3.0, ..Default::default() }];
        // the window says Flat; the row said Custom (its bands made it one)
        assert_eq!(crate::eqwin::preset_label(&state), "Flat");
        assert_eq!(eq_choice(&state), "builtin:Flat");
        assert!(crate::eqwin::eq_summary(&state).starts_with("Graphic: Flat + Parametric: 1 band"), "{}", crate::eqwin::eq_summary(&state));
        // a user's preset: its name in the window, the menu and the text (not "Graphic: Custom")
        state.eq.gains[3] = 2.0;
        state.eq.preset = eq::preset_name(&state.eq.gains);
        state.eq_presets.push(playerstate::EqPreset { name: "BTR7 tuning".into(), eq: state.eq.clone() });
        assert_eq!(crate::eqwin::preset_label(&state), "BTR7 tuning");
        assert_eq!(eq_choice(&state), "mine:BTR7 tuning");
        let text = crate::eqwin::eq_summary(&state);
        assert!(text.starts_with("BTR7 tuning: Graphic + Parametric: 1 band"), "{text}");
        let shown = eq_choices(&state).into_iter().find(|(v, _)| *v == eq_choice(&state)).unwrap().1;
        assert_eq!(shown, "BTR7 tuning");
        // changed by hand: Custom in both
        state.eq.gains[5] = 1.0;
        state.eq.preset = eq::preset_name(&state.eq.gains);
        assert_eq!((crate::eqwin::preset_label(&state), eq_choice(&state)), ("Custom".to_string(), "custom".to_string()));
        state.eq.enabled = false;
        assert_eq!((crate::eqwin::eq_summary(&state), eq_choice(&state)), ("Off".to_string(), "off".to_string()));
    }

    #[test]
    fn playback_info_controls_replaygain_and_the_loudness_job() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-audioinfo-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let music = tmp.join("Music").join("Invented Band").join("Levels");
        std::fs::create_dir_all(&music).unwrap();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        let tagged = flac(
            &music,
            1,
            "Tagged",
            0.25,
            &["REPLAYGAIN_TRACK_GAIN=-6.00 dB", "REPLAYGAIN_TRACK_PEAK=0.250000", "REPLAYGAIN_ALBUM_GAIN=-3.00 dB", "REPLAYGAIN_ALBUM_PEAK=0.250000"],
        );
        let loud = flac(&music, 2, "Loud", 0.25, &[]);
        let quiet = flac(&music, 3, "Quiet", 0.079, &[]);
        let before = [bytes(&tagged), bytes(&loud), bytes(&quiet)];
        let mut cfg = Settings::default();
        cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
        cfg.analyse_moods = false;
        assert_eq!((cfg.replaygain.as_str(), cfg.dither.as_str(), cfg.output_format.as_str()), ("Off", "TPDF", "32-bit float"));
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg, vec![]);
        // (and the check of the library folders' data after it, whose end starts the update's
        // analyses: ending during the loudness job below, it asked for a second run, which
        // found nothing left and left (0, 0, 0) as the job's result: PR #97's CI on Linux)
        run_until(&ctx, &mut p, "the library", |_| {}, |p| {
            p.lib.tracks.len() == 3 && p.lib_progress.is_none() && !p.libdata.checking() && !p.libdata.analyses_wait
        });

        // ---- ReplayGain is off: nothing is measured
        for _ in 0..5 {
            frame_with(&ctx, &mut p, vec![]);
        }
        assert!(!p.loudness_busy() && p.audio.last.is_none() && p.audio.book.lock().unwrap().songs.is_empty());
        assert!(!p.measure_loudness(false));
        p.play_list(vec![tagged.clone()], Some(&tagged), "Levels");
        run_until(&ctx, &mut p, "the tagged song playing", |_| {}, |p| p.engine.position().is_some_and(|x| x > 0.2));

        // ---- the Output section: its rows, and which of them are controls
        p.open_info();
        let t = shapes(&ctx, &mut p);
        let labels: Vec<&str> = rows(&p).iter().map(|(k, _)| *k).collect();
        assert_eq!(
            labels,
            ["Device", "Output", "Output format", "Dither", "Bit-perfect", "Resampling", "Resampling quality", "ReplayGain", "Volume", "Equalizer", "DSP", "Gapless"]
        );
        assert_eq!(row(&p, "Device"), "Null output (no sound)");
        assert_eq!(row(&p, "Output"), "44.1 kHz, 32-bit float, stereo");
        assert_eq!(row(&p, "Output format"), "32-bit float");
        assert_eq!(row(&p, "Dither"), "TPDF. Only used when the output format is 16-, 24- or 32-bit.");
        assert_eq!(row(&p, "Resampling"), "None: the device runs at the song's rate");
        assert_eq!((row(&p, "Resampling quality"), row(&p, "ReplayGain"), row(&p, "Gapless")), ("High".into(), "Off".into(), "On".into()));
        for s in ["Output", "Device", "Dither", "ReplayGain", "Resampling quality", "Output format", "System default", "TPDF", "High", audioout::DITHER_OFF] {
            assert!(has(&t, s), "{s}: {t:?}");
        }
        let kinds: Vec<Control> = p.audio.rects.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            [Control::Device, Control::OutputFormat, Control::Dither, Control::Quality, Control::ReplayGain, Control::Volume, Control::Equalizer, Control::Dsp, Control::Gapless]
        );
        // the window and every control fit the screen of the CI runners
        settle(&ctx, &mut p);
        for (k, r) in &p.audio.rects {
            assert!(r.left() >= 0.0 && r.right() <= WIDTH && r.top() >= 0.0 && r.bottom() <= HEIGHT && r.width() > 20.0, "{k:?} {r:?}");
        }
        assert_eq!(eq_choices(&p.state).first().unwrap().1, "Off");
        assert_eq!(eq_choices(&p.state).last().unwrap(), &("open".to_string(), "Open Equalizer…".to_string()));
        assert_eq!(eq_choice(&p.state), "off");

        // ---- ReplayGain from the menu: a click opens it, a click on Track chooses; saved, heard, measured
        settle(&ctx, &mut p);
        let rg = p.audio.rects.iter().find(|(k, _)| *k == Control::ReplayGain).unwrap().1;
        click(&ctx, &mut p, rg.left_top() + vec2(30.0, 10.0));
        let t = shapes(&ctx, &mut p);
        let track = t.iter().rev().find(|(s, r)| s == "Track" && r.left() >= rg.left()).expect("the menu's Track entry").1;
        click(&ctx, &mut p, track.center());
        assert_eq!(p.scanner.cfg.replaygain, "Track");
        assert_eq!(realhires::settings::load(None).replaygain, "Track", "saved at once");
        let mut status = vec![];
        run_until(&ctx, &mut p, "the tags' gain", |p| status.extend(p.status_line()), |p| gain_row(p).starts_with("Track gain"));
        assert_eq!(gain_row(&p), "Track gain −6.00 dB (from the song's tags)");
        assert_eq!(row(&p, "ReplayGain"), gain_row(&p));
        assert!(has(&shapes(&ctx, &mut p), "Track gain −6.00 dB (from the song's tags)"), "the note under the menu");
        run_until(&ctx, &mut p, "the loudness job", |p| status.extend(p.status_line()), |p| p.audio.last.is_some() && !p.loudness_busy());
        assert_eq!(p.audio.last, Some((2, 1, 0)), "two measured, the tagged one only noted");
        assert!(status.iter().any(|s| s.starts_with("Measuring loudness: ") && s.ends_with(" of 3 songs")), "{status:?}");
        assert_eq!(p.status_line(), None, "cleared when the job ends");
        let (l, q) = {
            let book = p.audio.book.lock().unwrap();
            assert_eq!(book.songs.len(), 2);
            (book.songs[loud.as_str()], book.songs[quiet.as_str()])
        };
        assert!(((l.lufs - q.lufs) - 10.0).abs() < 0.4 && l.peak_db.is_some(), "{l:?} {q:?}");
        let store = LoudnessStore::open(None).unwrap();
        assert_eq!(store.counts(), (2, 1));
        assert_eq!(store.get(&loud), Some(l));
        drop(store);
        assert!([bytes(&tagged), bytes(&loud), bytes(&quiet)] == before, "a song's file was changed");
        assert!(p.measure_loudness(false), "again: nothing is left to do");
        run_until(&ctx, &mut p, "the second run", |_| {}, |p| !p.loudness_busy());
        assert_eq!(p.audio.last, Some((0, 0, 0)));

        // ---- a song without tags: the measured gain; Album: the album's, from its measured songs
        p.play_list(vec![loud.clone(), quiet.clone()], Some(&loud), "Levels");
        run_until(&ctx, &mut p, "the measured gain", |_| {}, |p| gain_row(p).starts_with("Track gain") && gain_row(p).contains("measured"));
        let known = replaygain::Known { measured: Some(l), ..Default::default() };
        assert_eq!(gain_row(&p), replaygain::row_text("Track", replaygain::choose("Track", Some(&known), 0.0, true).as_ref(), true));
        p.info_action(Action::Setting("replaygain", "Album".into()));
        assert_eq!(p.scanner.cfg.replaygain, "Album");
        run_until(&ctx, &mut p, "the album's gain", |_| {}, |p| gain_row(p).starts_with("Album gain"));
        let album = replaygain::album_measured(&[l, q]);
        let known = replaygain::Known { measured: Some(l), album, ..Default::default() };
        assert_eq!(gain_row(&p), replaygain::row_text("Album", replaygain::choose("Album", Some(&known), 0.0, true).as_ref(), true));
        p.info_action(Action::Setting("replaygain", "Loud".into()));
        assert_eq!(p.scanner.cfg.replaygain, "Album", "not a choice");

        // ---- gapless, the equalizer, the device and the volume
        p.info_action(Action::Gapless(false));
        assert!(!p.scanner.cfg.gapless && !realhires::settings::load(None).gapless);
        assert_eq!(row(&p, "Gapless"), "Off");
        p.info_action(Action::Gapless(true));
        p.info_action(Action::Equalizer("builtin:Rock".into()));
        assert!(p.state.eq.enabled && p.state.eq.graphic_enabled && p.state.eq.preset == "Rock");
        assert_eq!(playerstate::load(None).eq.preset, "Rock");
        assert!(row(&p, "Equalizer").starts_with("Graphic: Rock"), "{}", row(&p, "Equalizer"));
        assert_eq!(eq_choice(&p.state), "builtin:Rock");
        p.info_action(Action::Equalizer("open".into()));
        assert!(p.eq_open);
        p.eq_open = false;
        p.info_action(Action::Equalizer("off".into()));
        assert!(!p.state.eq.enabled && !playerstate::load(None).eq.enabled);
        assert_eq!((row(&p, "Equalizer"), eq_choice(&p.state)), ("Off".to_string(), "off".to_string()));
        p.info_action(Action::Device("Some device".into()));
        assert_eq!(p.scanner.cfg.output_device, "Some device");
        assert_eq!(realhires::settings::load(None).output_device, "Some device");
        p.info_action(Action::Device(String::new()));
        assert_eq!(p.scanner.cfg.output_device, "");
        p.info_action(Action::Volume(0.5));
        assert_eq!(p.state.volume, 0.5);
        assert_eq!(row(&p, "Volume"), "−12.0 dB");

        // ---- the output format and dither
        p.info_action(Action::Setting("output_format", "16-bit".into()));
        assert_eq!(realhires::settings::load(None).output_format, "16-bit");
        run_until(&ctx, &mut p, "16-bit integers", |_| {}, |p| p.engine.info().is_some_and(|i| i.sample_format == Format::I16));
        assert_eq!(row(&p, "Output"), "44.1 kHz, 16-bit integer, stereo");
        assert_eq!((row(&p, "Output format"), row(&p, "Dither")), ("16-bit".to_string(), "TPDF".to_string()));
        assert!(!has(&shapes(&ctx, &mut p), audioout::DITHER_OFF), "the control applies now: no note");
        p.info_action(Action::Setting("dither", "Noise shaping".into()));
        assert_eq!(p.engine.info().unwrap().dither, "Noise shaping");
        assert_eq!(row(&p, "Dither"), "Noise shaping");
        p.info_action(Action::Setting("resampler_quality", "Very high".into()));
        assert_eq!((p.scanner.cfg.resampler_quality.as_str(), row(&p, "Resampling quality")), ("Very high", "Very high".to_string()));

        // ---- bit-perfect playback (from the Settings page): the volume and the format cannot apply
        p.settings_draft().bit_perfect = true;
        p.settings_changed();
        run_until(&ctx, &mut p, "bit-perfect playback", |_| {}, |p| p.scanner.cfg.bit_perfect);
        assert_eq!(p.settings_draft().dither, "Noise shaping", "the Settings page's draft holds what the controls chose");
        p.play_list(vec![tagged.clone()], Some(&tagged), "Levels");
        run_until(&ctx, &mut p, "ReplayGain with bit-perfect", |_| {}, |p| p.engine.info().is_some_and(|i| i.bit_perfect.starts_with("No: ")));
        assert_eq!(row(&p, "Bit-perfect"), "No: ReplayGain is on, so the samples are changed. The device still runs at 44.1 kHz.");
        assert_eq!(row(&p, "Volume"), format!("0.0 dB. {}", audioout::VOLUME_OFF));
        assert_eq!(row(&p, "Output format"), format!("16-bit. {}", audioout::FORMAT_OFF));
        assert_eq!(row(&p, "ReplayGain"), "Album gain −3.00 dB (from the song's tags)");
        settle(&ctx, &mut p);
        let t = shapes(&ctx, &mut p);
        assert!(has(&t, audioout::VOLUME_OFF) && has(&t, audioout::FORMAT_OFF), "{t:?}");
        for (k, r) in &p.audio.rects {
            assert!(r.right() <= WIDTH && r.bottom() <= HEIGHT, "{k:?} {r:?}");
        }
        p.info_action(Action::Volume(0.9));
        assert_eq!(p.state.volume, 0.5, "not used with bit-perfect playback");

        // ---- Japanese
        i18n::set_thread_language("ja");
        let t = shapes(&ctx, &mut p);
        for s in ["リプレイゲイン", "ディザ", "出力形式", "リサンプリング品質", "ノイズシェーピング", "最高", "アルバムゲイン −3.00 dB（曲のタグから）"] {
            assert!(has(&t, s), "{s}: {t:?}");
        }
        assert!(row(&p, "ビットパーフェクト").starts_with("いいえ：リプレイゲインがオンのため、サンプルが変更されます。"));
        assert!(row(&p, "音量").contains("ビットパーフェクト再生では使いません"));
        assert_eq!(eq_choices(&p.state).last().unwrap().1, "イコライザを開く…");
        i18n::set_thread_language("en");

        // ---- ReplayGain off again: the job is told to stop, and the song is bit-perfect again
        p.info_action(Action::Setting("replaygain", "Off".into()));
        assert!(p.audio.stop.load(Ordering::Relaxed));
        run_until(&ctx, &mut p, "bit-perfect again", |_| {}, |p| p.engine.info().is_some_and(|i| i.bit_perfect.starts_with("Yes: ")));
        assert_eq!(row(&p, "ReplayGain"), "Off");
        // a fixed rate from the Settings page
        p.settings_draft().resample_to = "96 kHz".into();
        p.settings_draft().bit_perfect = false;
        p.settings_changed();
        run_until(&ctx, &mut p, "the fixed rate", |_| {}, |p| p.engine.info().is_some_and(|i| i.rate == 96_000));
        let r = row(&p, "Resampling");
        assert!(r.starts_with("From 44.1 kHz to 96 kHz (") && r.ends_with("Very high quality). This rate is chosen in Settings."), "{r}");
        let saved = realhires::settings::load(None);
        assert_eq!(
            (saved.replaygain.as_str(), saved.dither.as_str(), saved.output_format.as_str(), saved.resample_to.as_str()),
            ("Off", "Noise shaping", "16-bit", "96 kHz")
        );
        let _ = Page::Settings;
        p.on_exit();
        assert!([bytes(&tagged), bytes(&loud), bytes(&quiet)] == before, "a song's file was changed");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
