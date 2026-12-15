//! The DSP chain and the DSP Manager in the egui player (2.5, docs/player-spec.md "11a.
//! The DSP chain and its components" and "11b. Third-party components"), as the Tk
//! player's `player_dsp.py` does it.
//!
//! * `Dsp` (`Player::dsp`): the components (the built-in ones and those of the components
//!   folder, `dspchain::load_components()`; read at start, after changes in the app and when
//!   the DSP Manager opens), the filters of the FFmpeg in use (asked in a thread at start: a
//!   component whose filter it lacks is shown as unavailable and left out), and the window.
//!   `Player::apply_dsp()` hands the chain (`dspchain::active()` over `state.dsp`) to the
//!   engine, which restarts the song at its position; `Player::dsp_changed()` also saves.
//! * `dsp_window()`: "DSP on"; Active (the chain in order: a switch per entry, drag to
//!   reorder or Up/Down, Remove, and the selected entry's parameters as sliders and menus
//!   with Reset); Available (built-in, then installed components, with author and
//!   description; double-click or Add; Import component…, Open components folder, Remove,
//!   which deletes the file); named chain presets (save, load, delete, export, import).
//!   VST plugins (item 11c, `vstwin.rs`): Available's "VST plugins" group holds Add VST
//!   plugin… (a file dialog, the question `vsthost::QUESTION` as a row, then the check in a
//!   process of its own); the plugins follow the chain in Active, each with its switch,
//!   moved among themselves (drag, Up/Down), removed, and set with sliders that show the
//!   plugin's own names and value texts, with Reset.  "DSP on" switches them too.
//! * Playback info's DSP row (`row_text()`, `audioinfo.rs`): "3 active" and DSP Manager….

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

use egui::{Align2, Rect, RichText, Sense};
use realhires::dspchain::{self as d, Component, Entry, Val};
use realhires::vsthost::{self as vst, SlotView};
use realhires::i18n::{self, tr_text};
use realhires::tr;

use crate::look::Palette;
use crate::player::Player;
use crate::phone::PhonePage;

/// The heights of the two lists and of the parameters' area (which scroll) for a screen of
/// this height: the window never grows taller than the screen (the CI runners' are 768 px).
fn heights(screen_h: f32) -> (f32, f32) {
    ((screen_h - 560.0).clamp(110.0, 220.0), (screen_h - 600.0).clamp(90.0, 220.0))
}

thread_local! {
    /// The components and FFmpeg's filters as the player has them now, for Playback info's
    /// DSP row (`row_text()`), which is made without the player at hand.
    static KNOWN: RefCell<(Vec<Component>, Option<Vec<String>>)> = RefCell::new((d::builtin().to_vec(), None));
    /// 2.5 (11c): how many VST plugins process the songs now (`Player::apply_vst()`)
    pub static VST_ACTIVE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The DSP row's text (what Copy copies): "Off" or "3 active" (translated), and why FFmpeg
/// refused the chain (`refused`: the engine's words, "" when it did not).
pub fn row_text(state: &d::DspState, refused: &str) -> String {
    let summary = KNOWN.with(|k| {
        let k = k.borrow();
        // (the VST plugins that are on count too)
        let n = d::count_active(state, &k.0, k.1.as_deref()) + if state.on { VST_ACTIVE.with(|c| c.get()) } else { 0 };
        if n == 0 {
            d::OFF.to_string()
        } else {
            format!("{n} active")
        }
    });
    let summary = tr_text(&summary);
    if refused.is_empty() {
        summary
    } else {
        tr!("{value}. {note}", value = summary, note = tr_text(d::REFUSED))
    }
}

/// A text of a component as shown: translated for the built-in ones, as written for others.
pub fn comp_text<'a>(c: &Component, text: &'a str) -> std::borrow::Cow<'a, str> {
    if c.builtin {
        std::borrow::Cow::Owned(i18n::tr(text).to_string())
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// A parameter's value as shown ("4 dB", "1.5×", "Normal").
pub fn value_shown(c: &Component, p: &d::Param, v: &Val) -> String {
    match &p.kind {
        d::Kind::Choice { choices, .. } => match choices.iter().find(|ch| ch.value == *v) {
            Some(ch) => comp_text(c, &ch.label).into_owned(),
            None => d::value_text(v),
        },
        d::Kind::Number { unit, .. } => {
            let text = d::value_text(v);
            if unit.is_empty() || unit == "×" || unit == ":1" {
                format!("{text}{unit}")
            } else {
                format!("{text} {unit}")
            }
        }
    }
}

/// The app's side of the DSP chain.
pub struct Dsp {
    pub components: Vec<Component>,
    /// the files of the components folder that are not components, and why
    pub problems: Vec<(String, String)>,
    /// the filters of the FFmpeg in use (None until known, or when they cannot be read)
    pub filters: Option<Vec<String>>,
    filters_rx: Option<Receiver<Option<Vec<String>>>>,
    /// the DSP Manager (one at a time)
    pub win: Option<DspWindow>,
    /// 2.5 (11c): the VST plugins
    pub vst: crate::vstwin::VstState,
}

impl Default for Dsp {
    fn default() -> Self {
        Dsp::new()
    }
}

impl Dsp {
    pub fn new() -> Dsp {
        let (components, problems) = d::load_components(None);
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("dsp-filters".into()).spawn(move || {
            let _ = tx.send(d::ffmpeg_filters());
        });
        let dsp = Dsp { components, problems, filters: None, filters_rx: Some(rx), win: None, vst: Default::default() };
        dsp.publish();
        dsp
    }

    fn publish(&self) {
        KNOWN.with(|k| *k.borrow_mut() = (self.components.clone(), self.filters.clone()));
    }

    pub fn component(&self, id: &str) -> Option<&Component> {
        d::component(&self.components, id)
    }

    pub fn unavailable(&self, c: &Component) -> String {
        d::unavailable(c, self.filters.as_deref())
    }
}

/// What the Manager asks before it does it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// "Save as preset…": the name being typed, and why it cannot be used
    SavePreset(String, String),
    DeletePreset(String),
    RemoveComponent(String),
    /// 2.5 (11c): Add VST plugin… for this file: "A VST plugin is a program…"
    AddVst(String),
}

/// The DSP Manager window.
pub struct DspWindow {
    /// the Active entry whose parameters are shown
    pub selected: Option<usize>,
    /// or the VST plugin (11c)
    pub vst_sel: Option<usize>,
    /// where the plugins' rows were drawn (tests, dragging)
    pub vst_rows: Vec<Rect>,
    drag_vst: bool,
    /// the component chosen in Available
    pub avail: Option<String>,
    /// the chain preset chosen in the menu
    pub preset: String,
    /// the last message (an error in red)
    pub note: (String, bool),
    pub ask: Option<Ask>,
    drag: Option<usize>,
    dragged: bool,
    /// where the Active rows and the Available rows were drawn (tests, dragging)
    pub rows: Vec<Rect>,
    pub avail_rows: Vec<(String, Rect)>,
    /// Where the Available list is shown, as its clip rectangle (as wide as the window; for tests).
    pub avail_list: Rect,
    /// where the buttons were drawn, by their English text (tests)
    pub buttons: HashMap<&'static str, Rect>,
    /// where the selected entry's parameters were drawn (sliders and menus; tests)
    pub params: Vec<(String, Rect)>,
    /// the selected plugin's parameters as it showed them: (plugin, rack version, parameters)
    vst_params: Option<(usize, u64, Vec<vst::ParamInfo>)>,
}

impl DspWindow {
    fn new() -> DspWindow {
        DspWindow {
            selected: None,
            vst_sel: None,
            vst_rows: vec![],
            drag_vst: false,
            avail: None,
            preset: String::new(),
            note: (String::new(), false),
            ask: None,
            drag: None,
            dragged: false,
            rows: vec![],
            avail_rows: vec![],
            avail_list: Rect::NOTHING,
            buttons: HashMap::new(),
            params: vec![],
            vst_params: None,
        }
    }

    pub fn say(&mut self, text: impl Into<String>, error: bool) {
        self.note = (text.into(), error);
    }
}

/// What a frame of the Manager asked for (done once it is drawn).
#[derive(Clone, Debug)]
enum Act {
    On(bool),
    Select(usize),
    Toggle(usize, bool),
    Move(usize, usize),
    Remove(usize),
    Param(usize, String, Val, bool),
    Reset(usize),
    Avail(String),
    Add(String),
    Ask(Ask),
    Typed(String),
    Cancel,
    SavePreset(String),
    LoadPreset(String),
    DeletePreset(String),
    RemoveComponent(String),
    ImportComponent,
    OpenFolder,
    ImportChain,
    ExportChain,
    DragEnd,
    // 2.5 (11c): the VST plugins
    VstSelect(usize),
    VstToggle(usize, bool),
    VstMove(usize, usize),
    VstRemove(usize),
    VstParam(usize, usize, f64, bool),
    VstReset(usize),
    PickVst,
    AddVst(String),
}

impl Player {
    /// Every frame: FFmpeg's filters, once the thread knows them.
    pub fn dsp_tick(&mut self) {
        self.vst_tick(); // 2.5 (11c): the VST plugins
        let Some(rx) = &self.dsp.filters_rx else { return };
        if let Ok(found) = rx.try_recv() {
            self.dsp.filters = found;
            self.dsp.filters_rx = None;
            self.dsp.publish();
            self.apply_dsp();
        }
    }

    /// The components folder read again.
    pub fn reload_components(&mut self) {
        let (components, problems) = d::load_components(None);
        self.dsp.components = components;
        self.dsp.problems = problems;
        self.dsp.publish();
        self.apply_dsp();
    }

    pub fn dsp_active(&self) -> Option<d::Active> {
        d::active(&self.state.dsp, &self.dsp.components, self.dsp.filters.as_deref())
    }

    pub fn apply_dsp(&mut self) {
        let chain = self.dsp_active();
        self.engine.set_dsp(chain);
    }

    /// A change of the chain: heard at once, and saved (`save`; else when the player saves next).
    pub fn dsp_changed(&mut self, save: bool) {
        self.apply_dsp();
        self.apply_vst(); // ("DSP on" switches the VST plugins too)
        if save {
            self.save_state();
        } else {
            self.state_dirty = true;
        }
    }

    /// Playback info's DSP row ("Off", "3 active"; translated; the VST plugins that are on count too).
    pub fn dsp_summary(&self) -> String {
        let n = d::count_active(&self.state.dsp, &self.dsp.components, self.dsp.filters.as_deref()) + self.vst_names().len();
        tr_text(&if n == 0 { d::OFF.to_string() } else { format!("{n} active") })
    }

    /// The DSP Manager (Settings → Playback, Playback info's DSP row, a right click on the
    /// equalizer button); the components folder is read again whenever it opens.
    pub fn open_dsp(&mut self) {
        self.reload_components();
        if self.dsp.win.is_none() {
            self.dsp.win = Some(DspWindow::new());
        }
    }

    fn entry_name(&self, e: &Entry) -> String {
        match self.dsp.component(&e.id) {
            None => tr!("{id} (not installed)", id = e.id),
            Some(c) => {
                let name = comp_text(c, &c.name).into_owned();
                if self.dsp.unavailable(c).is_empty() {
                    name
                } else {
                    tr!("{name} (not in this FFmpeg)", name = name)
                }
            }
        }
    }

    /// Import a component file into the components folder (Import component…).
    pub fn import_component_path(&mut self, path: &std::path::Path) -> Option<String> {
        match d::import_component(path, None) {
            Ok(c) => {
                self.reload_components();
                if let Some(w) = self.dsp.win.as_mut() {
                    w.avail = Some(c.id.clone());
                    w.say(tr!("{name} was installed.", name = c.name), false);
                }
                Some(c.id)
            }
            Err(e) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.say(tr_text(&e.0), true);
                }
                None
            }
        }
    }

    /// Import a chain preset file: kept as a preset (a taken name gets " 2") and loaded.
    pub fn import_chain_path(&mut self, path: &std::path::Path) -> Option<String> {
        let result = d::import_chain(path, &self.dsp.components).and_then(|(name, chain, missing)| {
            let taken: Vec<String> = self.state.dsp.presets.iter().map(|p| p.name.clone()).collect();
            let name = d::unique_name(&name, &taken, d::MAX_PRESET_NAME);
            d::save_preset(&mut self.state.dsp, &name, &chain, false).map(|n| (n, missing))
        });
        match result {
            Ok((name, missing)) => {
                self.load_dsp_preset(&name);
                if let Some(w) = self.dsp.win.as_mut() {
                    if missing.is_empty() {
                        w.say(tr!("The chain “{name}” was imported.", name = name), false);
                    } else {
                        w.say(
                            tr!("The chain “{name}” was imported. Not installed, so left out: {ids}.", name = name, ids = missing.join(", ")),
                            true,
                        );
                    }
                }
                Some(name)
            }
            Err(e) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.say(tr_text(&e.0), true);
                }
                None
            }
        }
    }

    /// Export the chain as a preset file (under the chosen preset's name).
    pub fn export_chain_path(&mut self, path: &std::path::Path) -> bool {
        let name = self.dsp.win.as_ref().map(|w| w.preset.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| tr!("DSP chain").to_string());
        let result = d::export_chain(&name, &self.state.dsp.chain, path);
        if let Some(w) = self.dsp.win.as_mut() {
            match &result {
                Ok(()) => w.say(tr!("The chain was exported to {file}.", file = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()), false),
                Err(e) => w.say(tr_text(&e.0), true),
            }
        }
        result.is_ok()
    }

    /// Load a chain preset: its chain replaces the chain, which is switched on.
    pub fn load_dsp_preset(&mut self, name: &str) {
        let Some(p) = self.state.dsp.preset(name).cloned() else { return };
        self.state.dsp.chain = p.chain;
        self.state.dsp.on = true;
        if let Some(w) = self.dsp.win.as_mut() {
            w.preset = name.to_string();
            w.selected = if self.state.dsp.chain.is_empty() { None } else { Some(0) };
            w.say(tr!("The chain “{name}” was loaded.", name = name), false);
        }
        self.dsp_changed(true);
    }

    /// Save the chain as a preset; the name's problem when it cannot be used.
    pub fn save_dsp_preset(&mut self, name: &str) -> Result<String, String> {
        let chain = self.state.dsp.chain.clone();
        match d::save_preset(&mut self.state.dsp, name, &chain, false) {
            Ok(n) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.preset = n.clone();
                    w.say(tr!("The chain was saved as “{name}”.", name = n), false);
                }
                self.save_state();
                Ok(n)
            }
            Err(e) => Err(tr_text(&e.0)),
        }
    }

    fn dsp_act(&mut self, act: Act) {
        let n = self.state.dsp.chain.len();
        match act {
            Act::On(on) => {
                self.state.dsp.on = on;
                self.dsp_changed(true);
            }
            Act::Select(i) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.selected = Some(i);
                    w.vst_sel = None;
                }
            }
            Act::Toggle(i, on) if i < n => {
                self.state.dsp.chain[i].on = on;
                self.dsp_changed(true);
            }
            Act::Move(from, to) if from < n && to < n && from != to => {
                let e = self.state.dsp.chain.remove(from);
                self.state.dsp.chain.insert(to, e);
                if let Some(w) = self.dsp.win.as_mut() {
                    w.selected = Some(to);
                    if w.drag.is_some() {
                        w.drag = Some(to);
                        w.dragged = true;
                    }
                }
                let dragging = self.dsp.win.as_ref().is_some_and(|w| w.drag.is_some());
                self.dsp_changed(!dragging);
            }
            Act::DragEnd => {
                let (dragged, plugins) =
                    self.dsp.win.as_mut().map(|w| ((std::mem::take(&mut w.dragged), w.drag.take()).0, std::mem::take(&mut w.drag_vst))).unwrap_or((false, false));
                if dragged && plugins {
                    self.vst_changed(true);
                } else if dragged {
                    self.dsp_changed(true);
                }
            }
            Act::Remove(i) if i < n => {
                self.state.dsp.chain.remove(i);
                let left = self.state.dsp.chain.len();
                if let Some(w) = self.dsp.win.as_mut() {
                    w.selected = if left == 0 { None } else { Some(i.min(left - 1)) };
                }
                self.dsp_changed(true);
            }
            Act::Param(i, key, v, last) if i < n => {
                let Some(c) = self.dsp.component(&self.state.dsp.chain[i].id).cloned() else { return };
                let Some(p) = c.param(&key) else { return };
                let v = d::clean_value(p, Some(&v));
                let mut params = d::clean_params(&c, &self.state.dsp.chain[i].params);
                if let Some(slot) = params.iter_mut().find(|(k, _)| *k == key) {
                    slot.1 = v;
                }
                if params != self.state.dsp.chain[i].params || last {
                    self.state.dsp.chain[i].params = params;
                    self.dsp_changed(last);
                }
            }
            Act::Reset(i) if i < n => {
                if let Some(c) = self.dsp.component(&self.state.dsp.chain[i].id) {
                    self.state.dsp.chain[i].params = d::default_params(c);
                    self.dsp_changed(true);
                }
            }
            Act::Avail(id) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.avail = Some(id);
                }
            }
            Act::Add(id) => {
                let Some(c) = self.dsp.component(&id).cloned() else { return };
                if n >= d::MAX_CHAIN {
                    if let Some(w) = self.dsp.win.as_mut() {
                        w.say(tr_text(d::CHAIN_TOO_LONG), true);
                    }
                    return;
                }
                self.state.dsp.chain.push(d::new_entry(&c));
                // adding a component means wanting to hear it
                self.state.dsp.on = true;
                if let Some(w) = self.dsp.win.as_mut() {
                    w.selected = Some(n);
                    w.say(tr!("{name} was added to the chain.", name = comp_text(&c, &c.name)), false);
                }
                self.dsp_changed(true);
            }
            Act::Ask(a) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.ask = Some(a);
                }
            }
            Act::Typed(text) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    if let Some(Ask::SavePreset(t, _)) = w.ask.as_mut() {
                        *t = text;
                    }
                }
            }
            Act::Cancel => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.ask = None;
                }
            }
            Act::SavePreset(name) => match self.save_dsp_preset(&name) {
                Ok(_) => {
                    if let Some(w) = self.dsp.win.as_mut() {
                        w.ask = None;
                    }
                }
                Err(why) => {
                    if let Some(w) = self.dsp.win.as_mut() {
                        w.ask = Some(Ask::SavePreset(name, why));
                    }
                }
            },
            Act::LoadPreset(name) => self.load_dsp_preset(&name),
            Act::DeletePreset(name) => {
                d::delete_preset(&mut self.state.dsp, &name);
                if let Some(w) = self.dsp.win.as_mut() {
                    w.ask = None;
                    w.preset.clear();
                    w.say(tr!("The chain “{name}” was deleted.", name = name), false);
                }
                self.save_state();
            }
            Act::RemoveComponent(id) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.ask = None;
                }
                let Some(c) = self.dsp.component(&id).cloned() else { return };
                if c.builtin {
                    return;
                }
                if !d::delete_component(&c) {
                    if let Some(w) = self.dsp.win.as_mut() {
                        w.say(tr!("The file of {name} could not be deleted.", name = c.name), true);
                    }
                    return;
                }
                self.state.dsp.chain.retain(|e| e.id != id);
                self.reload_components();
                if let Some(w) = self.dsp.win.as_mut() {
                    w.avail = None;
                    let left = self.state.dsp.chain.len();
                    w.selected = w.selected.filter(|i| *i < left);
                    w.say(tr!("{name} was removed.", name = c.name), false);
                }
                self.dsp_changed(true);
            }
            Act::ImportComponent => {
                if crate::folderbrowse::in_app() {
                    self.open_file_browser(crate::folderbrowse::Import::Component, tr!("Import component"), &["json"]);
                } else if let Some(path) = pick_json(tr!("Import component"), tr!("Component"), None) {
                    self.import_component_path(&path);
                }
            }
            Act::OpenFolder => {
                let dir = d::components_folder();
                match std::fs::create_dir_all(&dir) {
                    Ok(()) => crate::style::open_with_default_app(&dir.to_string_lossy()),
                    Err(e) => {
                        if let Some(w) = self.dsp.win.as_mut() {
                            w.say(tr!("The components folder {folder} could not be opened: {error}", folder = dir.display(), error = e), true);
                        }
                    }
                }
            }
            Act::ImportChain => {
                if crate::folderbrowse::in_app() {
                    self.open_file_browser(crate::folderbrowse::Import::Chain, tr!("Import DSP chain"), &["json"]);
                } else if let Some(path) = pick_json(tr!("Import DSP chain"), tr!("DSP chain"), None) {
                    self.import_chain_path(&path);
                }
            }
            // ---- 2.5 (11c): the VST plugins
            Act::VstSelect(i) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.vst_sel = Some(i);
                    w.selected = None;
                }
            }
            Act::VstToggle(i, on) => {
                self.dsp.vst.rack.set_on(i, on);
                if let Some(w) = self.dsp.win.as_mut() {
                    w.vst_sel = Some(i);
                    w.selected = None;
                }
                self.vst_changed(true);
            }
            Act::VstMove(from, to) => {
                if from != to && self.dsp.vst.rack.move_slot(from, to as isize - from as isize) {
                    let dragging = self.dsp.win.as_ref().is_some_and(|w| w.drag.is_some());
                    if let Some(w) = self.dsp.win.as_mut() {
                        w.vst_sel = Some(to);
                        if dragging {
                            w.drag = Some(to);
                            w.dragged = true;
                        }
                    }
                    self.vst_changed(!dragging);
                }
            }
            Act::VstRemove(i) => {
                let name = self.dsp.vst.rack.views().get(i).map(|s| vst::shown_name(&s.entry));
                let Some(name) = name else { return };
                self.dsp.vst.rack.remove(i);
                let left = self.dsp.vst.rack.len();
                if let Some(w) = self.dsp.win.as_mut() {
                    w.vst_sel = if left == 0 { None } else { Some(i.min(left - 1)) };
                    w.say(tr!("{name} was removed.", name = name), false);
                }
                self.vst_changed(true);
            }
            Act::VstParam(i, k, value, last) => {
                if self.dsp.vst.rack.set_param(i, k, value).is_some() {
                    self.vst_changed(last);
                }
            }
            Act::VstReset(i) => {
                self.dsp.vst.rack.reset(i);
                self.vst_changed(true);
            }
            Act::PickVst => {
                if self.dsp.vst.checking.is_none() {
                    if let Some(path) = pick_vst(tr!("Add VST plugin")) {
                        if let Some(w) = self.dsp.win.as_mut() {
                            w.ask = Some(Ask::AddVst(path.to_string_lossy().into_owned()));
                        }
                    }
                }
            }
            Act::AddVst(path) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.ask = None;
                }
                self.add_vst(&path);
            }
            Act::ExportChain => {
                let name = self.dsp.win.as_ref().map(|w| w.preset.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| tr!("DSP chain").to_string());
                if let Some(path) = pick_json(tr!("Export DSP chain"), tr!("DSP chain"), Some(format!("{name}.json"))) {
                    self.export_chain_path(&path);
                }
            }
            _ => {}
        }
    }
}

/// A button whose place is kept under its English `key` (tests click it there).
/// A JSON file chosen in the system's file dialog (`save_as`: the name proposed for a new file).
/// Tests never open a dialog (rfd cannot open one from a test thread on macOS): the question is
/// recorded in `ASKED`, and nothing is chosen.
fn pick_json(title: &str, filter: &str, save_as: Option<String>) -> Option<std::path::PathBuf> {
    #[cfg(test)]
    {
        let _ = (&filter, &save_as);
        tests::ASKED.with(|a| a.borrow_mut().push(title.to_string()));
        None
    }
    #[cfg(not(test))]
    {
        let dialog = crate::filepick::FileDialog::new().set_title(title).add_filter(filter, &["json"]);
        match save_as {
            Some(name) => dialog.set_file_name(name).save_file(),
            None => dialog.pick_file(),
        }
    }
}

/// A VST plugin file chosen in the system's file dialog (2.5, 11c).  Tests never open a dialog:
/// they put the file to choose in `vstwin`'s test queue (`CHOSEN`), else the question is
/// recorded in `ASKED` and nothing is chosen.
fn pick_vst(title: &str) -> Option<std::path::PathBuf> {
    #[cfg(test)]
    {
        if let Some(path) = tests::CHOSEN.with(|c| c.borrow_mut().pop()) {
            return Some(path.into());
        }
        tests::ASKED.with(|a| a.borrow_mut().push(title.to_string()));
        None
    }
    #[cfg(not(test))]
    {
        let (name, exts): (String, &[&str]) = match vst::app_system() {
            "windows" => (tr!("VST plugin").to_string(), &["dll"]),
            "macos" => (tr!("VST plugin").to_string(), &["vst", "dylib"]),
            _ => (tr!("VST plugin").to_string(), &["so"]),
        };
        crate::filepick::FileDialog::new().set_title(title).add_filter(name, exts).pick_file()
    }
}

fn button(ui: &mut egui::Ui, rects: &mut HashMap<&'static str, Rect>, key: &'static str, text: &str, enabled: bool) -> bool {
    let r = ui.add_enabled(enabled, egui::Button::new(text));
    rects.insert(key, r.rect);
    r.clicked()
}

/// Available's row for Add VST plugin… (2.5, 11c).
pub const VST_ROW: &str = "vst:add";

/// The DSP Manager (drawn every frame while it is open).
pub fn dsp_window(p: &mut Player, ctx: &egui::Context, pal: &Palette) {
    let Some(mut w) = p.dsp.win.take() else { return };
    let mut open = true;
    let mut done = false;
    let mut acts: Vec<Act> = vec![];
    let screen = ctx.content_rect();
    // never wider or taller than the screen (the CI runners' are 1024 x 768): the lists shrink and scroll
    let width = (screen.width() - 40.0).clamp(320.0, 920.0);
    let max_height = (screen.height() - 60.0).max(300.0);
    let refused = p.engine.dsp_error();
    let chain = p.state.dsp.chain.clone();
    let names: Vec<String> = chain.iter().map(|e| p.entry_name(e)).collect();
    let plugins = p.dsp.vst.rack.views(); // 2.5 (11c)
    w.buttons.clear();
    egui::Window::new(tr!("DSP Manager"))
        .id(egui::Id::unique("player-dsp-manager"))
        
        .collapsible(false)
        .resizable(false)
        .min_width(width)
        .max_width(width)
        .max_height(max_height)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .phone_page(ctx, &mut open, tr!("DSP Manager"))
        .show(ctx, |ui| {
            {
                ui.set_width(width - 20.0);
                // DSP on, and the summary (or why FFmpeg refused the chain)
                ui.horizontal(|ui| {
                    let mut on = p.state.dsp.on;
                    if ui.checkbox(&mut on, tr!("DSP on")).changed() {
                        acts.push(Act::On(on));
                    }
                    let mut status = p.dsp_summary();
                    let mut error = !refused.is_empty();
                    if !refused.is_empty() {
                        status = tr!("{value}. {note}", value = status, note = tr_text(d::REFUSED));
                    }
                    if let Some(file) = &p.dsp.vst.checking {
                        let note = tr!("Checking {file}…", file = vst::file_name(file));
                        status = tr!("{value}. {note}", value = status, note = note);
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    } else if !p.dsp.vst.note.is_empty() {
                        status = tr!("{value}. {note}", value = status, note = tr_text(&p.dsp.vst.note));
                        error = true;
                    }
                    let color = if error { pal.verdict_error } else { pal.secondary };
                    ui.add(egui::Label::new(RichText::new(status).small().color(color)).wrap());
                });
                ui.add_space(6.0);
                // the chain presets
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(tr!("Chain preset")).color(pal.secondary));
                    let shown = if w.preset.is_empty() { "—".to_string() } else { w.preset.clone() };
                    egui::ComboBox::from_id_salt("dsp-preset").selected_text(shown).width(180.0).show_ui(ui, |ui| {
                        for pr in &p.state.dsp.presets {
                            if ui.selectable_label(w.preset == pr.name, &pr.name).clicked() {
                                acts.push(Act::LoadPreset(pr.name.clone()));
                            }
                        }
                    });
                    if button(ui, &mut w.buttons, "Save as preset…", tr!("Save as preset…"), true) {
                        acts.push(Act::Ask(Ask::SavePreset(w.preset.clone(), String::new())));
                    }
                    if button(ui, &mut w.buttons, "Delete…", tr!("Delete…"), !w.preset.is_empty()) {
                        acts.push(Act::Ask(Ask::DeletePreset(w.preset.clone())));
                    }
                    if button(ui, &mut w.buttons, "Import…", tr!("Import…"), true) {
                        acts.push(Act::ImportChain);
                    }
                    if button(ui, &mut w.buttons, "Export…", tr!("Export…"), true) {
                        acts.push(Act::ExportChain);
                    }
                });
                // a question before something is done
                match w.ask.clone() {
                    Some(Ask::SavePreset(text, why)) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(tr!("Name of the chain:"));
                            let mut t = text.clone();
                            let r = ui.add(egui::TextEdit::singleline(&mut t).desired_width(220.0));
                            if r.changed() {
                                acts.push(Act::Typed(t.clone()));
                            }
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if button(ui, &mut w.buttons, "Save", tr!("Save"), true) || enter {
                                acts.push(Act::SavePreset(t.clone()));
                            }
                            if button(ui, &mut w.buttons, "Cancel", tr!("Cancel"), true) {
                                acts.push(Act::Cancel);
                            }
                        });
                        if !why.is_empty() {
                            ui.label(RichText::new(why).small().color(pal.verdict_error));
                        }
                    }
                    Some(Ask::DeletePreset(name)) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(tr!("Delete the chain “{name}”?", name = name));
                            if button(ui, &mut w.buttons, "Delete", tr!("Delete"), true) {
                                acts.push(Act::DeletePreset(name.clone()));
                            }
                            if button(ui, &mut w.buttons, "Cancel", tr!("Cancel"), true) {
                                acts.push(Act::Cancel);
                            }
                        });
                    }
                    Some(Ask::AddVst(path)) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(egui::Label::new(RichText::new(tr_text(vst::QUESTION)).strong()).wrap());
                            ui.label(RichText::new(vst::file_name(&path)).color(pal.secondary));
                            if button(ui, &mut w.buttons, "Add plugin", tr!("Add"), true) {
                                acts.push(Act::AddVst(path.clone()));
                            }
                            if button(ui, &mut w.buttons, "Cancel", tr!("Cancel"), true) {
                                acts.push(Act::Cancel);
                            }
                        });
                    }
                    Some(Ask::RemoveComponent(id)) => {
                        let name = p.dsp.component(&id).map(|c| c.name.clone()).unwrap_or(id.clone());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(tr!("Remove the component “{name}”? Its file is deleted from the components folder.", name = name));
                            if button(ui, &mut w.buttons, "Remove", tr!("Remove"), true) {
                                acts.push(Act::RemoveComponent(id.clone()));
                            }
                            if button(ui, &mut w.buttons, "Cancel", tr!("Cancel"), true) {
                                acts.push(Act::Cancel);
                            }
                        });
                    }
                    None => {}
                }
                ui.add_space(8.0);
                let (list_h, params_h) = heights(screen.height());
                ui.columns(2, |cols| {
                    active_column(&mut cols[0], p, pal, &mut w, (&chain, &names, &plugins), &mut acts, (list_h, params_h));
                    available_column(&mut cols[1], p, pal, &mut w, &mut acts, list_h);
                });
                ui.separator();
                ui.horizontal(|ui| {
                    if !w.note.0.is_empty() {
                        let color = if w.note.1 { pal.verdict_error } else { pal.secondary };
                        ui.add(egui::Label::new(RichText::new(&w.note.0).small().color(color)).wrap());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, &mut w.buttons, "Done", tr!("Done"), true) {
                            done = true;
                        }
                    });
                });
            }
        });
    if done {
        open = false;
    }
    // a drag ends with the pointer's release
    if w.drag.is_some() && !ctx.input(|i| i.pointer.primary_down()) {
        acts.push(Act::DragEnd);
    }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !ctx.egui_wants_keyboard_input() {
        if w.ask.is_some() {
            w.ask = None;
        } else {
            open = false;
        }
    }
    p.dsp.win = Some(w);
    for a in acts {
        p.dsp_act(a);
    }
    if !open {
        p.dsp.win = None;
        p.save_state();
    }
}

#[allow(clippy::too_many_arguments)]
fn active_column(
    ui: &mut egui::Ui,
    p: &Player,
    pal: &Palette,
    w: &mut DspWindow,
    (chain, names, plugins): (&[Entry], &[String], &[SlotView]),
    acts: &mut Vec<Act>,
    (list_h, params_h): (f32, f32),
) {
    ui.label(RichText::new(tr!("Active")).font(crate::look::title(15.0)).color(pal.text));
    w.rows.clear();
    w.params.clear();
    egui::ScrollArea::vertical().id_salt("dsp-active").min_scrolled_height(list_h).max_height(list_h).show(ui, |ui| {
        ui.set_min_height(list_h);
        if chain.is_empty() {
            ui.label(RichText::new(tr!("The chain is empty: add components from Available.")).small().color(pal.secondary));
        }
        for (i, e) in chain.iter().enumerate() {
            let r = ui
                .horizontal(|ui| {
                    let mut on = e.on;
                    if ui.checkbox(&mut on, "").on_hover_text(tr!("On")).changed() {
                        acts.push(Act::Toggle(i, on));
                    }
                    let text = if e.on { RichText::new(&names[i]) } else { RichText::new(&names[i]).color(pal.secondary) };
                    // the whole row's width, so that it is easy to take and drag
                    // (the text at the left: an atom that grows takes the rest of the row)
                    let row = egui::Button::selectable(w.selected == Some(i), (text, egui::Atom::grow())).min_size(egui::vec2(ui.available_width(), 0.0));
                    let r = ui.add(row).interact(Sense::click_and_drag());
                    if r.clicked() {
                        acts.push(Act::Select(i));
                    }
                    if r.drag_started() {
                        w.drag = Some(i);
                        w.drag_vst = false;
                        acts.push(Act::Select(i));
                    }
                })
                .response
                .rect;
            w.rows.push(r);
        }
        // 2.5 (11c): the VST plugins, after the chain
        w.vst_rows.clear();
        if !plugins.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(tr!("VST plugins")).small().strong().color(pal.secondary));
        }
        for (i, s) in plugins.iter().enumerate() {
            let name = Player::vst_row_name(s);
            let r = ui
                .horizontal(|ui| {
                    let mut on = s.entry.on;
                    if ui.checkbox(&mut on, "").on_hover_text(tr!("On")).changed() {
                        acts.push(Act::VstToggle(i, on));
                    }
                    let text = if s.entry.on && s.loaded { RichText::new(name) } else { RichText::new(name).color(pal.secondary) };
                    let row = egui::Button::selectable(w.vst_sel == Some(i), (text, egui::Atom::grow())).min_size(egui::vec2(ui.available_width(), 0.0));
                    let r = ui.add(row).interact(Sense::click_and_drag());
                    if r.clicked() {
                        acts.push(Act::VstSelect(i));
                    }
                    if r.drag_started() {
                        w.drag = Some(i);
                        w.drag_vst = true;
                        acts.push(Act::VstSelect(i));
                    }
                })
                .response
                .rect;
            w.vst_rows.push(r);
        }
    });
    // dragging: the entry moves to the row under the pointer (a plugin among the plugins)
    if let (Some(from), Some(pos)) = (w.drag, ui.ctx().pointer_latest_pos()) {
        let rows = if w.drag_vst { &w.vst_rows } else { &w.rows };
        if let Some(to) = rows.iter().position(|r| pos.y >= r.top() && pos.y < r.bottom()) {
            if to != from {
                acts.push(if w.drag_vst { Act::VstMove(from, to) } else { Act::Move(from, to) });
            }
        }
    }
    let vsel = w.vst_sel.filter(|i| *i < plugins.len());
    let sel = w.selected.filter(|i| *i < chain.len() && vsel.is_none());
    ui.horizontal_wrapped(|ui| {
        let (up, down, n) = match (vsel, sel) {
            (Some(i), _) => (i > 0, i + 1 < plugins.len(), true),
            (None, Some(i)) => (i > 0, i + 1 < chain.len(), true),
            _ => (false, false, false),
        };
        if button(ui, &mut w.buttons, "Up", tr!("Up"), up) {
            acts.push(match vsel {
                Some(i) => Act::VstMove(i, i - 1),
                None => Act::Move(sel.unwrap(), sel.unwrap() - 1),
            });
        }
        if button(ui, &mut w.buttons, "Down", tr!("Down"), down) {
            acts.push(match vsel {
                Some(i) => Act::VstMove(i, i + 1),
                None => Act::Move(sel.unwrap(), sel.unwrap() + 1),
            });
        }
        if button(ui, &mut w.buttons, "Remove entry", tr!("Remove"), n) {
            acts.push(match vsel {
                Some(i) => Act::VstRemove(i),
                None => Act::Remove(sel.unwrap()),
            });
        }
    });
    ui.add(
        egui::Label::new(
            RichText::new(tr!("Drag a component to change the order: the chain runs from the top down, after the equalizer."))
                .small()
                .color(pal.secondary),
        )
        .wrap(),
    );
    ui.add_space(6.0);
    if let Some(i) = vsel {
        vst_params(ui, p, pal, w, &plugins[i], i, acts, params_h);
        return;
    }
    let Some(i) = sel else {
        ui.label(RichText::new(tr!("Choose a component of the chain to set it.")).strong());
        return;
    };
    let e = &chain[i];
    let comp = p.dsp.component(&e.id);
    ui.horizontal(|ui| {
        ui.label(RichText::new(&names[i]).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(ui, &mut w.buttons, "Reset", tr!("Reset"), comp.is_some_and(|c| !c.params.is_empty())) {
                acts.push(Act::Reset(i));
            }
            let mut on = e.on;
            if ui.checkbox(&mut on, tr!("On")).changed() {
                acts.push(Act::Toggle(i, on));
            }
        });
    });
    let Some(c) = comp else {
        ui.add(egui::Label::new(RichText::new(tr!("This component is not installed: import its file, or remove it from the chain.")).small().color(pal.secondary)).wrap());
        return;
    };
    let why = p.dsp.unavailable(c);
    if !why.is_empty() {
        ui.add(egui::Label::new(RichText::new(tr_text(&why)).small().color(pal.verdict_error)).wrap());
    }
    if c.params.is_empty() {
        ui.label(RichText::new(tr!("This component has nothing to set.")).small().color(pal.secondary));
        return;
    }
    let values = d::clean_params(c, &e.params);
    egui::ScrollArea::vertical().id_salt("dsp-params").max_height(params_h).show(ui, |ui| {
        egui::Grid::new("dsp-params-grid").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
            for param in &c.params {
                let value = values.iter().find(|(k, _)| *k == param.key).map(|(_, v)| v.clone()).unwrap_or_else(|| param.default());
                ui.label(RichText::new(comp_text(c, &param.label)).color(pal.secondary));
                match &param.kind {
                    d::Kind::Number { min, max, step, .. } => {
                        let mut v = value.num().unwrap_or(*min);
                        ui.spacing_mut().slider_width = 160.0;
                        let mut s = egui::Slider::new(&mut v, *min..=*max).show_value(false);
                        if *step > 0.0 {
                            s = s.step_by(*step);
                        }
                        let r = ui.add(s);
                        w.params.push((param.key.clone(), r.rect));
                        if r.changed() || r.drag_stopped() {
                            acts.push(Act::Param(i, param.key.clone(), Val::Num(v), !r.dragged()));
                        }
                        ui.label(value_shown(c, param, &Val::Num(v)));
                    }
                    d::Kind::Choice { choices, .. } => {
                        let shown = value_shown(c, param, &value);
                        let r = egui::ComboBox::from_id_salt(("dsp-param", param.key.as_str())).selected_text(shown).width(150.0).show_ui(ui, |ui| {
                            for ch in choices {
                                if ui.selectable_label(ch.value == value, comp_text(c, &ch.label)).clicked() {
                                    acts.push(Act::Param(i, param.key.clone(), ch.value.clone(), true));
                                }
                            }
                        });
                        w.params.push((param.key.clone(), r.response.rect));
                        ui.label("");
                    }
                }
                ui.end_row();
            }
        });
    });
}

/// The selected VST plugin's parameters: sliders with the plugin's own names and value texts
/// (asked from the plugin once per change of the rack), Reset and its On switch.
#[allow(clippy::too_many_arguments)]
fn vst_params(ui: &mut egui::Ui, p: &Player, pal: &Palette, w: &mut DspWindow, s: &SlotView, i: usize, acts: &mut Vec<Act>, params_h: f32) {
    let version = p.dsp.vst.rack.version();
    if w.vst_params.as_ref().is_none_or(|(at, v, _)| *at != i || *v != version) {
        w.vst_params = Some((i, version, p.dsp.vst.rack.params(i)));
    }
    let params = w.vst_params.as_ref().map(|(_, _, ps)| ps.clone()).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(RichText::new(Player::vst_row_name(s)).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(ui, &mut w.buttons, "Reset", tr!("Reset"), !params.is_empty()) {
                acts.push(Act::VstReset(i));
            }
            let mut on = s.entry.on;
            if ui.checkbox(&mut on, tr!("On")).changed() {
                acts.push(Act::VstToggle(i, on));
            }
        });
    });
    if !s.entry.vendor.is_empty() {
        ui.label(RichText::new(tr!("By {author}", author = s.entry.vendor)).small().color(pal.secondary));
    }
    if s.waiting {
        ui.label(RichText::new(tr!("Switch it on to load it.")).small().color(pal.secondary));
    } else if !s.error.is_empty() {
        ui.add(egui::Label::new(RichText::new(tr_text(&s.error)).small().color(pal.verdict_error)).wrap());
    } else if params.is_empty() {
        ui.label(RichText::new(tr!("This plugin has nothing to set.")).small().color(pal.secondary));
    }
    if params.is_empty() {
        return;
    }
    egui::ScrollArea::vertical().id_salt("dsp-vst-params").max_height(params_h).show(ui, |ui| {
        egui::Grid::new("dsp-vst-params-grid").num_columns(3).spacing([10.0, 6.0]).show(ui, |ui| {
            for (k, param) in params.iter().enumerate() {
                ui.label(RichText::new(&param.name).color(pal.secondary));
                let mut v = param.value;
                ui.spacing_mut().slider_width = 160.0;
                let r = ui.add(egui::Slider::new(&mut v, 0.0..=1.0).show_value(false));
                w.params.push((format!("vst:{k}"), r.rect));
                if r.changed() || r.drag_stopped() {
                    acts.push(Act::VstParam(i, k, v, !r.dragged()));
                }
                ui.label(param.value_text());
                ui.end_row();
            }
        });
    });
}

fn available_column(ui: &mut egui::Ui, p: &Player, pal: &Palette, w: &mut DspWindow, acts: &mut Vec<Act>, list_h: f32) {
    ui.label(RichText::new(tr!("Available")).font(crate::look::title(15.0)).color(pal.text));
    w.avail_rows.clear();
    egui::ScrollArea::vertical().id_salt("dsp-available").min_scrolled_height(list_h + 40.0).max_height(list_h + 40.0).show(ui, |ui| {
        ui.set_min_height(list_h + 40.0);
        let theirs = p.dsp.components.iter().any(|c| !c.builtin);
        for (group, builtin) in [(tr!("Built-in"), true), (tr!("Installed"), false)] {
            ui.label(RichText::new(group).small().strong().color(pal.secondary));
            if !builtin && !theirs {
                ui.label(RichText::new(tr!("None yet: import a component file.")).small().color(pal.secondary));
            }
            for c in p.dsp.components.iter().filter(|c| c.builtin == builtin) {
                let unavailable = !p.dsp.unavailable(c).is_empty();
                let name = comp_text(c, &c.name).into_owned();
                let text = if unavailable { RichText::new(name).color(pal.secondary) } else { RichText::new(name) };
                let r = ui.selectable_label(w.avail.as_deref() == Some(c.id.as_str()), text);
                if r.clicked() {
                    acts.push(Act::Avail(c.id.clone()));
                }
                if r.double_clicked() {
                    acts.push(Act::Add(c.id.clone()));
                }
                // only the part of the row that is shown (a row scrolled away is under other widgets)
                let shown = r.rect.intersect(ui.clip_rect());
                if shown.height() >= r.rect.height() * 0.5 {
                    w.avail_rows.push((c.id.clone(), shown));
                }
            }
        }
        // 2.5 (11c): the VST plugins
        ui.label(RichText::new(tr!("VST plugins")).small().strong().color(pal.secondary));
        let r = ui.selectable_label(w.avail.as_deref() == Some(VST_ROW), tr!("Add VST plugin…"));
        if r.clicked() {
            acts.push(Act::Avail(VST_ROW.into()));
        }
        if r.double_clicked() {
            acts.push(Act::PickVst);
        }
        let shown = r.rect.intersect(ui.clip_rect());
        if shown.height() >= r.rect.height() * 0.5 {
            w.avail_rows.push((VST_ROW.into(), shown));
        }
        w.avail_list = ui.clip_rect();
    });
    let vst_row = w.avail.as_deref() == Some(VST_ROW);
    let chosen = w.avail.as_deref().and_then(|id| p.dsp.component(id));
    let mut lines: Vec<String> = vec![];
    match chosen {
        None if vst_row => lines.push(tr_text(vst::NOTE)),
        None => lines.push(tr!("Double-click a component, or choose it and click Add, to put it at the end of the chain.").to_string()),
        Some(c) => {
            if !c.description.is_empty() {
                lines.push(comp_text(c, &c.description).into_owned());
            }
            if c.builtin {
                lines.push(tr!("By {author}", author = realhires::APP_NAME));
            } else {
                if !c.author.is_empty() {
                    lines.push(tr!("By {author}", author = c.author));
                }
                if !c.homepage.is_empty() {
                    lines.push(c.homepage.clone());
                }
                let file = c.file.as_deref().and_then(|f| std::path::Path::new(f).file_name()).map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
                lines.push(tr!("File: {file}", file = file));
            }
            let why = p.dsp.unavailable(c);
            if !why.is_empty() {
                lines.push(tr_text(&why));
            }
        }
    }
    ui.add(egui::Label::new(RichText::new(lines.join("\n")).small().color(pal.secondary)).wrap());
    ui.horizontal_wrapped(|ui| {
        let checking = p.dsp.vst.checking.is_some();
        if button(ui, &mut w.buttons, "Add", tr!("Add"), chosen.is_some() || (vst_row && !checking)) {
            acts.push(match chosen {
                Some(c) => Act::Add(c.id.clone()),
                None => Act::PickVst,
            });
        }
        if button(ui, &mut w.buttons, "Remove…", tr!("Remove…"), chosen.is_some_and(|c| !c.builtin)) {
            acts.push(Act::Ask(Ask::RemoveComponent(chosen.unwrap().id.clone())));
        }
        if button(ui, &mut w.buttons, "Import component…", tr!("Import component…"), true) {
            acts.push(Act::ImportComponent);
        }
        if button(ui, &mut w.buttons, "Open components folder", tr!("Open components folder"), true) {
            acts.push(Act::OpenFolder);
        }
        if button(ui, &mut w.buttons, "Add VST plugin…", tr!("Add VST plugin…"), !checking && p.dsp.vst.loaded) {
            acts.push(Act::PickVst);
        }
    });
    if !p.dsp.problems.is_empty() {
        let text: Vec<String> = p.dsp.problems.iter().map(|(n, why)| tr!("{file}: {why}", file = n, why = tr_text(why))).collect();
        ui.add(egui::Label::new(RichText::new(text.join("\n")).small().color(pal.verdict_error)).wrap());
    }
}

#[cfg(test)]
pub(crate) mod tests {
    thread_local! {
        /// The file dialogs the Manager asked for (`pick_json()`): a test never opens one.
        pub(crate) static ASKED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
        /// The files a test "chooses" in Add VST plugin…'s dialog (`pick_vst()`, 2.5).
        pub(crate) static CHOSEN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    use super::*;
    use egui::{pos2, vec2, Event, PointerButton, Pos2};
    use realhires::settings::Settings;
    use realhires::{musiclib, playerstate};
    use std::time::{Duration, Instant};

    const W: f32 = 1024.0;
    const H: f32 = 768.0;

    fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
        let output = ctx.run_ui(raw, |ui| p.ui(ui));
        let mut out = vec![];
        output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
        output.drop_without_applying_deltas();
        out
    }

    fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
        for _ in 0..4 {
            run(ctx, p, vec![]);
        }
        run(ctx, p, vec![])
    }

    fn press(ctx: &egui::Context, p: &mut Player, at: Pos2, button: PointerButton) {
        run(ctx, p, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run(ctx, p, vec![Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() }]);
        }
        run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
        settle(ctx, p);
    }

    #[track_caller]
    fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        press(ctx, p, at, PointerButton::Primary);
        no_dialog(&format!("the click at {at:?} (line {})", std::panic::Location::caller().line()));
    }

    /// A click meant for a button of the Manager must never have opened a file dialog.
    fn no_dialog(what: &str) {
        let asked = ASKED.with(|a| a.borrow().clone());
        assert!(asked.is_empty(), "{what} opened the file dialog(s) {asked:?}");
    }

    /// Click the Manager's button `key` (its English text), found again after a settled frame.
    fn button(ctx: &egui::Context, p: &mut Player, key: &str) {
        settle(ctx, p);
        let w = p.dsp.win.as_ref().unwrap();
        let r = *w.buttons.get(key).unwrap_or_else(|| panic!("no button {key}"));
        let others: Vec<String> = w.buttons.iter().filter(|(k, b)| **k != key && b.contains(r.center())).map(|(k, _)| k.to_string()).collect();
        press(ctx, p, r.center(), PointerButton::Primary);
        no_dialog(&format!("the click on “{key}” at {r:?} (also under it: {others:?})"));
    }

    /// Choose the Available row `id`, scrolling the list until it is shown.
    fn avail(ctx: &egui::Context, p: &mut Player, id: &str) {
        settle(ctx, p);
        let mut r = None;
        for _ in 0..40 {
            let w = p.dsp.win.as_ref().unwrap();
            r = w.avail_rows.iter().find(|(x, _)| x == id).map(|(_, r)| *r);
            if r.is_some() {
                break;
            }
            // over the list (its clip rectangle is as wide as the window: take a shown row's x)
            let x = w.avail_rows.first().map(|(_, r)| r.center().x).unwrap_or(w.avail_list.center().x);
            let at = pos2(x, w.avail_list.center().y);
            run(ctx, p, vec![Event::PointerMoved(at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -60.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() }]);
            settle(ctx, p);
        }
        let r = r.unwrap_or_else(|| panic!("the row {id} never came into view"));
        if r.bottom() > H || r.top() < 0.0 {
            panic!("the row {id} is not on the screen: {r:?}");
        }
        click(ctx, p, r.center());
        assert_eq!(p.dsp.win.as_ref().unwrap().avail.as_deref(), Some(id));
    }

    fn ids(p: &Player) -> Vec<String> {
        p.state.dsp.chain.iter().map(|e| e.id.clone()).collect()
    }

    fn saved(p: &Player) -> d::DspState {
        let _ = p;
        playerstate::load(None).dsp
    }

    /// The chain as player.json keeps it (the parameters in the order of their keys).
    fn kept(p: &Player) -> Vec<Entry> {
        d::clean_state(Some(&p.state.dsp.to_json())).chain
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// The window titled `title`: its rectangle (the area of the layer its title is on).
    fn window(ctx: &egui::Context, texts: &[(String, Rect)], title: &str) -> Option<Rect> {
        texts.iter().filter(|(t, _)| t == title).find_map(|(_, r)| {
            let layer = ctx.layer_id_at(r.center())?;
            let area = ctx.memory(|m| m.area_rect(layer.id))?;
            (layer.order == egui::Order::Middle && r.top() - area.top() < 30.0).then_some(area)
        })
    }

    fn find(texts: &[(String, Rect)], text: &str) -> Option<Rect> {
        texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
    }

    #[test]
    fn the_dsp_manager_builds_the_chain_the_engine_runs() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-dspwin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let comps = tmp.join("components");
        std::fs::create_dir_all(&comps).unwrap();
        let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/components");
        std::fs::copy(docs.join("vocal-presence.json"), comps.join("vocal-presence.json")).unwrap();
        std::fs::write(comps.join("broken.json"), "{not json").unwrap();
        let downloads = tmp.join("downloads");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::copy(docs.join("night-mode.json"), downloads.join("night.json")).unwrap();
        std::fs::write(
            downloads.join("friend.json"),
            r#"{"format": "universal-music-player-dsp-chain", "version": 1, "name": "From a friend", "chain": [{"id": "builtin.treble", "params": {"gain": 6}}, {"id": "nobody.gone"}]}"#,
        )
        .unwrap();
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(d::COMPONENTS_ENV, &comps);
        let mut cfg = Settings::default();
        cfg.theme = "Light".into();
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        run_until(&ctx, &mut p, "FFmpeg's filters", |p| p.dsp.filters_rx.is_none());
        assert_eq!(p.dsp.components.last().map(|c| c.id.as_str()), Some("examples.vocal-presence"));
        assert_eq!(p.dsp.problems, vec![("broken.json".to_string(), d::NOT_A_COMPONENT.to_string())]);

        p.open_dsp();
        let texts = settle(&ctx, &mut p);
        let win = window(&ctx, &texts, "DSP Manager").expect("the DSP Manager is open");
        assert!(win.left() >= -0.5 && win.right() <= W + 0.5 && win.top() >= -0.5 && win.bottom() <= H + 0.5, "{win:?} is on the 1024 x 768 screen");
        assert!(find(&texts, "broken.json: This file is not a component of Universal Music Player.").is_some());
        assert!(find(&texts, "Off").is_some() && !p.state.dsp.on && p.engine.dsp_chain().is_none());

        // ---- Available: choose and Add (the chain is switched on and heard at once)
        avail(&ctx, &mut p, "builtin.bass");
        let texts = settle(&ctx, &mut p);
        assert!(texts.iter().any(|(t, _)| t.starts_with("Raises the low frequencies.")), "the description is shown");
        button(&ctx, &mut p, "Add");
        avail(&ctx, &mut p, "builtin.swap");
        button(&ctx, &mut p, "Add");
        assert_eq!(ids(&p), ["builtin.bass", "builtin.swap"]);
        assert!(p.state.dsp.on);
        assert_eq!(p.engine.dsp_chain(), p.dsp_active());
        assert_eq!(p.engine.dsp_chain().map(|a| a.len()), Some(2));
        assert_eq!(saved(&p).chain, kept(&p), "saved at once");
        let texts = settle(&ctx, &mut p);
        assert!(find(&texts, "2 active").is_some());

        // ---- drag Swap above Bass boost
        let rows = p.dsp.win.as_ref().unwrap().rows.clone();
        let (from, to) = (rows[1].center(), rows[0].center());
        run(&ctx, &mut p, vec![Event::PointerMoved(from)]);
        run(&ctx, &mut p, vec![Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
        for k in 1..=6 {
            run(&ctx, &mut p, vec![Event::PointerMoved(from.lerp(to, k as f32 / 6.0))]);
        }
        run(&ctx, &mut p, vec![Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        settle(&ctx, &mut p);
        assert_eq!(ids(&p), ["builtin.swap", "builtin.bass"]);
        assert_eq!(saved(&p).chain, kept(&p), "the new order is saved when the drag ends");
        assert!(p.engine.dsp_chain().unwrap().filter(44_100.0).unwrap().ends_with("pan=stereo|c0=c1|c1=c0,bass=g=4:f=100:w=0.5"));

        // ---- the switch of an entry (left of its row)
        let row = p.dsp.win.as_ref().unwrap().rows[0];
        click(&ctx, &mut p, pos2(row.left() + 8.0, row.center().y));
        assert!(!p.state.dsp.chain[0].on);
        assert_eq!(p.engine.dsp_chain().map(|a| a.len()), Some(1));
        let texts = settle(&ctx, &mut p);
        assert!(find(&texts, "1 active").is_some());
        let row = p.dsp.win.as_ref().unwrap().rows[0];
        click(&ctx, &mut p, pos2(row.left() + 8.0, row.center().y));
        assert!(p.state.dsp.chain[0].on);

        // ---- Up, Down and the parameters of the selected entry
        let row = p.dsp.win.as_ref().unwrap().rows[1];
        click(&ctx, &mut p, row.center());
        assert_eq!(p.dsp.win.as_ref().unwrap().selected, Some(1));
        button(&ctx, &mut p, "Up");
        assert_eq!(ids(&p), ["builtin.bass", "builtin.swap"]);
        assert_eq!(p.dsp.win.as_ref().unwrap().selected, Some(0));
        settle(&ctx, &mut p);
        let slider = p.dsp.win.as_ref().unwrap().params.iter().find(|(k, _)| k == "gain").expect("the Boost slider").1;
        click(&ctx, &mut p, pos2(slider.right() - 1.0, slider.center().y));
        assert_eq!(p.state.dsp.chain[0].params[0], ("gain".to_string(), Val::Num(12.0)));
        assert!(p.engine.dsp_chain().unwrap().filter(44_100.0).unwrap().contains("bass=g=12:f=100"));
        let texts = settle(&ctx, &mut p);
        assert!(find(&texts, "12 dB").is_some());
        button(&ctx, &mut p, "Reset");
        assert_eq!(p.state.dsp.chain[0].params, vec![("gain".to_string(), Val::Num(4.0)), ("freq".to_string(), Val::Num(100.0))]);
        // a choice is a menu (the leveller's Response)
        avail(&ctx, &mut p, "builtin.leveller");
        button(&ctx, &mut p, "Add");
        settle(&ctx, &mut p);
        let menu = p.dsp.win.as_ref().unwrap().params.iter().find(|(k, _)| k == "speed").expect("the Response menu").1;
        click(&ctx, &mut p, menu.center());
        let texts = settle(&ctx, &mut p);
        let slow = texts.iter().filter(|(t, _)| t == "Slow").map(|(_, r)| *r).next_back().expect("the menu's Slow");
        click(&ctx, &mut p, slow.center());
        assert_eq!(p.state.dsp.chain[2].params[2], ("speed".to_string(), Val::Num(101.0)));

        // ---- chain presets: save, export, change the chain, load, import
        button(&ctx, &mut p, "Save as preset…");
        assert!(matches!(p.dsp.win.as_ref().unwrap().ask, Some(Ask::SavePreset(..))));
        p.dsp.win.as_mut().unwrap().ask = Some(Ask::SavePreset("Evening".into(), String::new()));
        button(&ctx, &mut p, "Save");
        assert_eq!(p.dsp.win.as_ref().unwrap().preset, "Evening");
        assert_eq!(saved(&p).presets.iter().map(|x| x.name.clone()).collect::<Vec<_>>(), ["Evening"]);
        // the same name again says why it cannot be used
        button(&ctx, &mut p, "Save as preset…");
        p.dsp.win.as_mut().unwrap().ask = Some(Ask::SavePreset("evening".into(), String::new()));
        button(&ctx, &mut p, "Save");
        assert_eq!(p.dsp.win.as_ref().unwrap().ask, Some(Ask::SavePreset("evening".into(), "You already have a chain called “evening”.".into())));
        button(&ctx, &mut p, "Cancel");
        let exported = tmp.join("evening.json");
        assert!(p.export_chain_path(&exported));
        let (name, chain) = d::parse_chain(&std::fs::read_to_string(&exported).unwrap(), "").unwrap();
        assert_eq!((name.as_str(), chain.len()), ("Evening", 3));
        button(&ctx, &mut p, "Remove entry");
        assert_eq!(ids(&p).len(), 2);
        p.load_dsp_preset("Evening");
        assert_eq!(ids(&p), ["builtin.bass", "builtin.swap", "builtin.leveller"]);
        assert_eq!(p.import_chain_path(&exported).as_deref(), Some("Evening 2"));
        assert_eq!(p.import_chain_path(&downloads.join("friend.json")).as_deref(), Some("From a friend"));
        assert_eq!(ids(&p), ["builtin.treble"]);
        assert!(p.dsp.win.as_ref().unwrap().note.0.contains("nobody.gone"));
        // Delete… asks first
        p.dsp.win.as_mut().unwrap().preset = "Evening 2".into();
        button(&ctx, &mut p, "Delete…");
        button(&ctx, &mut p, "Delete");
        assert_eq!(saved(&p).presets.iter().map(|x| x.name.clone()).collect::<Vec<_>>(), ["Evening", "From a friend"]);

        // ---- components: import a file, refuse another, remove one (its file is deleted)
        assert_eq!(p.import_component_path(&downloads.join("night.json")).as_deref(), Some("examples.night-mode"));
        let theirs: Vec<String> = p.dsp.components.iter().filter(|c| !c.builtin).map(|c| c.id.clone()).collect();
        assert_eq!(theirs, ["examples.night-mode", "examples.vocal-presence"]);
        std::fs::write(downloads.join("evil.json"), r#"{"format": "universal-music-player-component", "version": 1, "id": "ann.evil", "name": "Evil", "filter": "amovie=x=1"}"#).unwrap();
        assert_eq!(p.import_component_path(&downloads.join("evil.json")), None);
        assert!(p.dsp.win.as_ref().unwrap().note.0.starts_with("The FFmpeg filter “amovie” cannot be used"));
        avail(&ctx, &mut p, "examples.night-mode");
        button(&ctx, &mut p, "Add");
        assert_eq!(ids(&p), ["builtin.treble", "examples.night-mode"]);
        let file = p.dsp.component("examples.night-mode").unwrap().file.clone().unwrap();
        button(&ctx, &mut p, "Remove…");
        button(&ctx, &mut p, "Remove");
        assert!(!std::path::Path::new(&file).exists());
        assert_eq!(ids(&p), ["builtin.treble"]);

        // ---- the engine refused the chain: the status says so, and Playback info's row too
        p.engine.refuse_dsp_for_test("Option not found");
        let texts = settle(&ctx, &mut p);
        assert!(texts.iter().any(|(t, _)| t.contains(d::REFUSED)));
        p.engine.set_dsp(None);
        p.apply_dsp();

        // ---- Playback info: the DSP row, and its DSP Manager… is the same window
        let rows = crate::audioinfo::output_rows(p.engine.info().as_ref(), &p.state, &p.scanner.cfg);
        assert_eq!(rows.iter().find(|(k, _)| *k == "DSP").map(|(_, v)| v.as_str()), Some("1 active"));
        // ---- DSP off: nothing runs, the chain is kept; Esc closes the window
        let texts = settle(&ctx, &mut p);
        let on = find(&texts, "DSP on").unwrap();
        click(&ctx, &mut p, pos2(on.left() - 8.0, on.center().y));
        assert!(!p.state.dsp.on && p.engine.dsp_chain().is_none() && !saved(&p).on);
        assert_eq!(ids(&p), ["builtin.treble"]);
        run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        settle(&ctx, &mut p);
        assert!(p.dsp.win.is_none());

        // ---- a right click on the equalizer button opens it
        settle(&ctx, &mut p);
        let eq = p.eq_button.expect("the equalizer button was drawn");
        press(&ctx, &mut p, eq.center(), PointerButton::Secondary);
        assert!(p.dsp.win.is_some(), "the right click opened the DSP Manager");
        assert!(!p.eq_open, "and not the Equalizer");

        // ---- in Japanese: the window still fits, and the built-in components are translated
        i18n::set_thread_language("ja");
        settle(&ctx, &mut p);
        for _ in 0..20 {
            // the list is still scrolled down from choosing an installed component: back to its top
            let w = p.dsp.win.as_ref().unwrap();
            let x = w.avail_rows.first().map(|(_, r)| r.center().x).unwrap_or(w.avail_list.center().x);
            let at = pos2(x, w.avail_list.center().y);
            run(&ctx, &mut p, vec![Event::PointerMoved(at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 120.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() }]);
        }
        let texts = settle(&ctx, &mut p);
        let title = i18n::tr("DSP Manager").to_string();
        assert_ne!(title, "DSP Manager");
        let win = window(&ctx, &texts, &title).expect("the DSP Manager in Japanese");
        assert!(win.right() <= W + 0.5 && win.bottom() <= H + 0.5, "{win:?}");
        assert!(find(&texts, i18n::tr("Crossfeed for headphones")).is_some());
        // a third-party component is shown as written (it is lower in the list, scrolled away here)
        let theirs = p.dsp.component("examples.vocal-presence").unwrap();
        assert_eq!(comp_text(theirs, &theirs.name), "Vocal presence");
        i18n::set_thread_language("en");
        let asked = ASKED.with(|a| a.borrow().clone());
        assert!(asked.is_empty(), "a click meant for another button opened the file dialog(s) {asked:?}");
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
