//! VST plugins in the egui player (2.5, docs/player-spec.md "11c. VST adapter"), as the Tk
//! player's `player_vst.py` does it.
//!
//! * `VstState` (`Player::dsp.vst`): the app's `realhires::vsthost::Rack`, loaded in a thread
//!   at start from `state.dsp.vst` (a plugin whose file changed since it was checked is
//!   checked again first; a start that crashed loading them switches them off,
//!   `vsthost::LoadGuard`).  `Player::apply_vst()` gives the rack to the engine while "DSP
//!   on" is on and a plugin is on; `Player::vst_changed()` keeps a change in player.json.
//! * `Player::add_vst()`: the plugin file is checked in a process of its own (the app's own
//!   executable with `vsthost::PROBE_ARG`, `probe_command()`), in a thread, and added only
//!   when it passed.  The DSP Manager (`dspwin.rs`) shows the plugins after the chain in
//!   Active, and Add VST plugin… in Available.

use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use realhires::i18n::tr_text;
use realhires::tr;
use realhires::vsthost::{self as v, Info, Rack};

use crate::player::Player;

/// The child of a check in the GUI tests: this test binary, running only `tests::probe_child`.
#[cfg(test)]
pub const CHILD_ENV: &str = "REALHIRES_VST_PROBE_CHILD";

/// How the check's process is started: the app's own executable with `PROBE_ARG` (main.rs
/// runs `vsthost::probe_main()` then).
pub fn probe_command(plugin: &str, answer: &str) -> Command {
    let exe = std::env::current_exe().unwrap_or_else(|_| "universal-music-player".into());
    let mut c = realhires::probe::command(exe);
    #[cfg(not(test))]
    c.args([v::PROBE_ARG, plugin, answer]);
    #[cfg(test)]
    {
        c.args(["--exact", "vstwin::tests::probe_child", "--nocapture", "--test-threads=1", "-q"]);
        c.env(CHILD_ENV, format!("{plugin}\n{answer}"));
    }
    c
}

pub(crate) fn new_rack() -> Arc<Rack> {
    Arc::new(Rack::new(Box::new(|path: &str| v::probe(path, probe_command, v::PROBE_TIMEOUT))))
}

pub(crate) fn guard() -> v::LoadGuard {
    let path = realhires::playerstate::default_path();
    let folder = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    v::LoadGuard::new(&folder)
}

/// The app's side of the VST plugins.
pub struct VstState {
    pub rack: Arc<Rack>,
    /// the rack holds the plugins of player.json
    pub loaded: bool,
    started: bool,
    load_rx: Option<Receiver<()>>,
    /// the file being checked
    pub checking: Option<String>,
    check_rx: Option<Receiver<Result<Info, String>>>,
    /// a sentence for the DSP Manager (the load guard's)
    pub note: String,
}

impl Default for VstState {
    fn default() -> Self {
        VstState {
            rack: new_rack(),
            loaded: false,
            started: false,
            load_rx: None,
            checking: None,
            check_rx: None,
            note: String::new(),
        }
    }
}

impl Player {
    /// Every frame: the plugins loaded at start, and the answer of a check.
    pub fn vst_tick(&mut self) {
        if !self.dsp.vst.started {
            self.dsp.vst.started = true;
            let mut entries = self.state.dsp.vst.clone();
            let guard = guard();
            let crashed = guard.crashed_before();
            if crashed {
                // that start crashed loading them: none is loaded now, each one when it is switched on
                for e in entries.iter_mut() {
                    e.on = false;
                }
                self.state.dsp.vst = entries.clone();
                if !entries.is_empty() {
                    self.dsp.vst.note = v::GUARD_OFF.into();
                }
                self.save_state();
            }
            let (tx, rx) = channel();
            let (rack, ctx) = (self.dsp.vst.rack.clone(), self.ctx.clone());
            let _ = std::thread::Builder::new().name("vst-load".into()).spawn(move || {
                guard.during(|| rack.load(&entries, !crashed));
                let _ = tx.send(());
                ctx.request_repaint();
            });
            self.dsp.vst.load_rx = Some(rx);
        }
        if let Some(rx) = &self.dsp.vst.load_rx {
            if rx.try_recv().is_ok() {
                self.dsp.vst.load_rx = None;
                self.dsp.vst.loaded = true;
                self.apply_vst();
            }
        }
        if let Some(rx) = &self.dsp.vst.check_rx {
            if let Ok(result) = rx.try_recv() {
                self.dsp.vst.check_rx = None;
                self.vst_checked(result);
            }
        }
    }

    pub fn vst_active(&self) -> bool {
        self.state.dsp.on && self.dsp.vst.loaded && self.dsp.vst.rack.active()
    }

    /// The plugins that process the songs now (none while "DSP on" is off).
    pub fn vst_names(&self) -> Vec<String> {
        if self.vst_active() {
            self.dsp.vst.rack.active_names()
        } else {
            vec![]
        }
    }

    pub fn apply_vst(&mut self) {
        let rack = if self.vst_active() { Some(self.dsp.vst.rack.clone()) } else { None };
        let n = rack.as_ref().map(|r| r.active_names().len()).unwrap_or(0);
        crate::dspwin::VST_ACTIVE.with(|c| c.set(n)); // (Playback info's DSP row counts them)
        self.engine.set_vst(rack);
    }

    /// A plugin was added, removed, moved, switched or set: heard at once, kept in
    /// player.json (`save`; else when the player saves next).
    pub fn vst_changed(&mut self, save: bool) {
        if self.dsp.vst.loaded {
            self.state.dsp.vst = self.dsp.vst.rack.entries();
        }
        self.apply_vst();
        if save {
            self.save_state();
        } else {
            self.state_dirty = true;
        }
    }

    /// Check the plugin file `path` in a process of its own (in a thread); it is added when
    /// it passed (`vst_tick()`).  False when a check runs already or the plugins are loading.
    pub fn add_vst(&mut self, path: &str) -> bool {
        if self.dsp.vst.checking.is_some() || !self.dsp.vst.loaded {
            return false;
        }
        if self.dsp.vst.rack.len() >= realhires::dspchain::MAX_VST {
            if let Some(w) = self.dsp.win.as_mut() {
                w.say(tr_text(v::TOO_MANY), true);
            }
            return true;
        }
        let (tx, rx) = channel();
        let (file, ctx) = (path.to_string(), self.ctx.clone());
        let _ = std::thread::Builder::new().name("vst-check".into()).spawn(move || {
            let _ = tx.send(v::probe(&file, probe_command, v::PROBE_TIMEOUT));
            ctx.request_repaint();
        });
        self.dsp.vst.checking = Some(path.to_string());
        self.dsp.vst.check_rx = Some(rx);
        if let Some(w) = self.dsp.win.as_mut() {
            w.say(tr!("Checking {file}…", file = v::file_name(path)), false);
        }
        true
    }

    fn vst_checked(&mut self, result: Result<Info, String>) {
        let Some(path) = self.dsp.vst.checking.take() else { return };
        let added = result.and_then(|info| self.dsp.vst.rack.add(&path, &info));
        match added {
            Ok(i) => {
                // adding a plugin means wanting to hear it
                self.state.dsp.on = true;
                self.vst_changed(true);
                let name = self.dsp.vst.rack.views().get(i).map(|s| v::shown_name(&s.entry)).unwrap_or_default();
                if let Some(w) = self.dsp.win.as_mut() {
                    w.vst_sel = Some(i);
                    w.selected = None;
                    w.say(tr!("{name} was added after the chain.", name = name), false);
                }
            }
            Err(why) => {
                if let Some(w) = self.dsp.win.as_mut() {
                    w.say(tr_text(&why), true);
                }
            }
        }
    }

    /// A plugin's name as Active shows it ("Gain (VST)", "Gain (not found)").
    pub fn vst_row_name(s: &v::SlotView) -> String {
        let name = v::shown_name(&s.entry);
        if s.missing {
            tr_text(&v::shown_not_found(&name))
        } else if !s.loaded && !s.waiting {
            tr_text(&v::shown_failed(&name))
        } else {
            tr!("{name} (VST)", name = name)
        }
    }
}

#[cfg(test)]
pub mod tests {
    use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
    use realhires::i18n;
    use realhires::settings::Settings;
    use realhires::vsthost as v;
    use realhires::{dspchain as d, musiclib, playerstate};
    use std::time::{Duration, Instant};

    use crate::dspwin::VST_ROW;
    use crate::player::Player;

    const W: f32 = 1024.0;
    const H: f32 = 768.0;

    #[test]
    fn probe_child() {
        // (does nothing unless a test started this binary as a check's process)
        if let Ok(args) = std::env::var(super::CHILD_ENV) {
            let args: Vec<String> = args.split('\n').map(str::to_string).collect();
            realhires::vsthost::probe_main(&args);
        }
    }

    fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))),
            events,
            ..Default::default()
        };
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

    fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
        run(ctx, p, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run(
                ctx,
                p,
                vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
        run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
        settle(ctx, p);
    }

    /// Click the Manager's button `key` (its English text), found again after a settled frame.
    fn button(ctx: &egui::Context, p: &mut Player, key: &str) {
        settle(ctx, p);
        let r = *p.dsp.win.as_ref().unwrap().buttons.get(key).unwrap_or_else(|| panic!("no button {key}"));
        assert!(r.bottom() <= H && r.right() <= W, "the button {key} is off the screen: {r:?}");
        click(ctx, p, r.center());
    }

    /// Choose the Available row `id`, scrolling the list until it is shown (down first, then up).
    fn avail(ctx: &egui::Context, p: &mut Player, id: &str) {
        settle(ctx, p);
        let mut r = None;
        for step in 0..60 {
            let w = p.dsp.win.as_ref().unwrap();
            r = w.avail_rows.iter().find(|(x, _)| x == id).map(|(_, r)| *r);
            if r.is_some() {
                break;
            }
            let x = w.avail_rows.first().map(|(_, r)| r.center().x).unwrap_or(w.avail_list.center().x);
            let at = pos2(x, w.avail_list.center().y);
            let dy = if step < 20 { -60.0 } else { 60.0 };
            run(
                ctx,
                p,
                vec![
                    Event::PointerMoved(at),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, dy),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: Default::default(),
                    },
                ],
            );
            settle(ctx, p);
        }
        let r = r.unwrap_or_else(|| panic!("the row {id} never came into view"));
        click(ctx, p, r.center());
        assert_eq!(p.dsp.win.as_ref().unwrap().avail.as_deref(), Some(id));
    }

    fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
        let t0 = Instant::now();
        while !done(p) {
            assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(15));
        }
        settle(ctx, p);
    }

    fn note(p: &Player) -> String {
        p.dsp.win.as_ref().unwrap().note.0.clone()
    }

    fn has(texts: &[(String, Rect)], text: &str) -> bool {
        texts.iter().any(|(t, r)| t == text && r.bottom() <= H + 0.5 && r.right() <= W + 0.5)
    }

    /// Add VST plugin…: the file "chosen", the question answered with Add, the check waited for.
    fn add_plugin(ctx: &egui::Context, p: &mut Player, file: &str, how: &str) {
        crate::dspwin::tests::CHOSEN.with(|c| c.borrow_mut().push(file.to_string()));
        button(ctx, p, how);
        let texts = settle(ctx, p);
        assert!(
            matches!(&p.dsp.win.as_ref().unwrap().ask, Some(crate::dspwin::Ask::AddVst(f)) if f == file),
            "the question is asked first"
        );
        assert!(has(&texts, &i18n::tr_text(v::QUESTION)), "the question is shown");
        button(ctx, p, "Add plugin");
        run_until(ctx, p, "the check", |p| p.dsp.vst.checking.is_none());
    }

    #[test]
    fn vst_plugins_in_the_dsp_manager() {
        let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_thread_language("en");
        let tmp = std::env::temp_dir().join(format!("rhr-vstwin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("components")).unwrap();
        let Some(plugins) = v::test_plugins::build(&tmp.join("plugins")) else { return };
        std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
        std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
        std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
        std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
        std::env::set_var(crate::audio::BACKEND_ENV, "null");
        std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
        std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
        std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
        std::env::set_var(d::COMPONENTS_ENV, tmp.join("components"));
        let mut cfg = Settings::default();
        cfg.theme = "Dark".into();
        cfg.analyse_moods = false;
        realhires::settings::save(&cfg, None).unwrap();
        let ctx = egui::Context::default();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        run_until(&ctx, &mut p, "the plugins loaded", |p| p.dsp.vst.loaded && p.dsp.filters.is_some());
        p.open_dsp();
        settle(&ctx, &mut p);

        // ---- Available's VST group: its note; refused plugins say why and are never added
        avail(&ctx, &mut p, VST_ROW);
        let texts = settle(&ctx, &mut p);
        assert!(has(&texts, v::NOTE), "the note about VST plugins is shown");
        add_plugin(&ctx, &mut p, &plugins["synth"], "Add");
        assert_eq!(note(&p), v::INSTRUMENT);
        add_plugin(&ctx, &mut p, &plugins["crash"], "Add VST plugin…");
        assert_eq!(note(&p), v::CRASHED);
        assert!(p.dsp.vst.rack.is_empty() && playerstate::load(None).dsp.vst.is_empty());
        // Cancel asks nothing more
        crate::dspwin::tests::CHOSEN.with(|c| c.borrow_mut().push(plugins["gain"].clone()));
        button(&ctx, &mut p, "Add VST plugin…");
        button(&ctx, &mut p, "Cancel");
        assert!(p.dsp.win.as_ref().unwrap().ask.is_none() && p.dsp.vst.checking.is_none());

        // ---- the gain plugin passes: added after the chain, switched on, heard
        add_plugin(&ctx, &mut p, &plugins["gain"], "Add VST plugin…");
        assert_eq!(note(&p), "Test Gain was added after the chain.");
        assert!(p.state.dsp.on && p.engine.vst_rack().is_some() && p.dsp.win.as_ref().unwrap().vst_sel == Some(0));
        let saved = playerstate::load(None).dsp;
        assert_eq!(
            (saved.vst.len(), saved.vst[0].path.as_str(), saved.vst[0].name.as_str()),
            (1, plugins["gain"].as_str(), "Test Gain")
        );
        let texts = settle(&ctx, &mut p);
        assert!(
            has(&texts, "Test Gain (VST)")
                && has(&texts, "1 active")
                && has(&texts, "0.0 dB")
                && has(&texts, "Polarity")
        );
        // its parameters: the plugin's own names and value texts
        let slider = p.dsp.win.as_ref().unwrap().params.iter().find(|(k, _)| k == "vst:0").expect("the Gain slider").1;
        click(&ctx, &mut p, pos2(slider.right() - 1.0, slider.center().y));
        let texts = settle(&ctx, &mut p);
        assert!(has(&texts, "12.0 dB"), "the plugin's own value text");
        assert_eq!(playerstate::load(None).dsp.vst[0].params[0], 1.0);
        assert!(v::decode_chunk(playerstate::load(None).dsp.vst[0].chunk.as_deref())
            .is_some_and(|c| c.starts_with(b"GNC1")));
        button(&ctx, &mut p, "Reset");
        assert_eq!(playerstate::load(None).dsp.vst[0].params, vec![(2.0f32 / 3.0) as f64, 0.0]);

        // ---- a chain entry and a second plugin; plugins move among themselves, after the chain
        avail(&ctx, &mut p, "builtin.bass");
        button(&ctx, &mut p, "Add");
        assert_eq!(p.state.dsp.chain.len(), 1);
        add_plugin(&ctx, &mut p, &plugins["gain"], "Add VST plugin…");
        assert_eq!(p.dsp.vst.rack.len(), 2);
        assert_eq!(p.dsp.win.as_ref().unwrap().vst_sel, Some(1));
        let w = p.dsp.win.as_ref().unwrap();
        assert!(w.rows[0].bottom() <= w.vst_rows[0].top(), "the plugins come after the chain");
        p.dsp.vst.rack.set_param(1, 1, 1.0); // (the second one inverted)
        button(&ctx, &mut p, "Up");
        assert_eq!(p.dsp.win.as_ref().unwrap().vst_sel, Some(0));
        assert_eq!(playerstate::load(None).dsp.vst.iter().map(|e| e.params[1]).collect::<Vec<_>>(), vec![1.0, 0.0]);
        // the switch of a plugin (left of its row); "DSP on" switches the plugins too
        let row = p.dsp.win.as_ref().unwrap().vst_rows[0];
        click(&ctx, &mut p, pos2(row.left() + 8.0, row.center().y));
        assert!(!playerstate::load(None).dsp.vst[0].on);
        let texts = settle(&ctx, &mut p);
        assert!(has(&texts, "2 active"));
        assert_eq!(p.vst_names(), vec!["Test Gain".to_string()]);
        let rows = crate::audioinfo::output_rows(p.engine.info().as_ref(), &p.state, &p.scanner.cfg);
        assert_eq!(rows.iter().find(|(k, _)| *k == "DSP").map(|(_, v)| v.as_str()), Some("2 active"));
        let on = texts.iter().find(|(t, _)| t == "DSP on").unwrap().1;
        click(&ctx, &mut p, pos2(on.left() - 8.0, on.center().y));
        assert!(!p.state.dsp.on && p.engine.vst_rack().is_none());
        click(&ctx, &mut p, pos2(on.left() - 8.0, on.center().y));
        assert!(p.state.dsp.on && p.engine.vst_rack().is_some());
        // Remove
        let row = p.dsp.win.as_ref().unwrap().vst_rows[1];
        click(&ctx, &mut p, row.center());
        button(&ctx, &mut p, "Remove entry");
        assert_eq!(note(&p), "Test Gain was removed.");
        assert_eq!(playerstate::load(None).dsp.vst.len(), 1);

        // ---- in Japanese: the window fits, the texts are translated (the plugin's own are not)
        i18n::set_thread_language("ja");
        let texts = settle(&ctx, &mut p);
        assert!(has(&texts, i18n::tr("VST plugins")) && i18n::tr("VST plugins") != "VST plugins");
        assert!(has(&texts, &i18n::tr("{name} (VST)").replace("{name}", "Test Gain")));
        let w = p.dsp.win.as_ref().unwrap();
        for (key, r) in &w.buttons {
            assert!(r.right() <= W + 0.5 && r.bottom() <= H + 0.5, "{key} at {r:?} is off the 1024 x 768 screen");
        }
        i18n::set_thread_language("en");
        let asked = crate::dspwin::tests::ASKED.with(|a| a.borrow().clone());
        assert!(asked.is_empty(), "a file dialog was opened: {asked:?}");
        p.dsp.win = None;
        p.on_exit();
        drop(p);

        // ---- a start with the plugin: loaded again with its values
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        run_until(&ctx, &mut p, "the plugins loaded again", |p| p.dsp.vst.loaded);
        assert_eq!(v::with_plugin(&p.dsp.vst.rack, 0, |pl| pl.params()), Some(vec![(2.0f32 / 3.0) as f64, 1.0]));
        assert!(!p.dsp.vst.rack.active(), "it was switched off");
        p.on_exit();
        drop(p);
        // ---- a start after one that crashed loading them: none loaded, all off, the Manager says why
        let guard = tmp.join("vst-loading");
        std::fs::write(&guard, "x").unwrap();
        let mut entries = playerstate::load(None);
        entries.dsp.vst[0].on = true;
        playerstate::save(&entries, None).unwrap();
        let mut p = Player::new(&ctx, cfg.clone(), vec![]);
        run_until(&ctx, &mut p, "the plugins (not) loaded", |p| p.dsp.vst.loaded);
        let views = p.dsp.vst.rack.views();
        assert!(views[0].waiting && !views[0].entry.on && p.engine.vst_rack().is_none());
        assert_eq!(p.dsp.vst.note, v::GUARD_OFF);
        assert!(!guard.exists());
        p.open_dsp();
        let texts = settle(&ctx, &mut p);
        assert!(texts.iter().any(|(t, _)| t.contains(v::GUARD_OFF)));
        let row = p.dsp.win.as_ref().unwrap().vst_rows[0];
        click(&ctx, &mut p, pos2(row.left() + 8.0, row.center().y));
        assert!(p.dsp.vst.rack.active() && p.engine.vst_rack().is_some(), "switched on: loaded");
        p.on_exit();
        drop(p);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
