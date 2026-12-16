//! 2.14 (issue #13 item 7) in the egui player (the tests; Rust app only), headlessly in a
//! 1024 x 768 window like the CI runners' screens: the equalizer chosen by the output device
//! or the kind of device.
//!
//! * The Equalizer window shows the output device (Settings → Playback → Output device) and
//!   pairs it with a built-in preset from its menu; the paired preset plays at once, is kept in
//!   player.json, and leaves the player's own equalizer ("eq") as it was.
//! * A change by hand lasts until the output device changes: another device without a pairing
//!   gets the player's own equalizer back, and the paired device its paired preset again (the
//!   hand change is gone); so does the next launch.
//! * A kind of device (all Speakers) is paired as well, a device's own pairing beats its kind's,
//!   and a pairing is removed under Other paired devices.
//! * By default the paired preset also plays a song with an equalizer of its own (the songs'
//!   own are not sent to the audio engine while it is in use); with Settings → Playback → When
//!   a song has its own equalizer = The song's own equalizer, the song keeps its own.
//! * In Japanese the rows are translated and the window still holds its content.

use egui::{pos2, vec2, Event, Pos2, Rect};
use realhires::deviceeq::{self, WINS};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::Player;

const W: f32 = 1024.0;
const H: f32 = 768.0;

fn isolate(tmp: &std::path::Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    v
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..5 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
}

/// Where the Equalizer window drew `id` ("device", "kind", "remove:<key>").
fn rect_of(p: &Player, id: &str) -> Rect {
    p.device_eq.rects.iter().find(|(k, _)| k == id).map(|(_, r)| *r).unwrap_or_else(|| panic!("{id:?} in {:?}", p.device_eq.rects))
}

/// Open the pairing menu `id` and pick `text` in it.
fn pick(ctx: &egui::Context, p: &mut Player, id: &str, text: &str) {
    settle(ctx, p);
    let menu = rect_of(p, id);
    assert!(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H)).contains_rect(menu), "{id:?} on the screen: {menu:?}");
    click(ctx, p, menu.center());
    let texts = settle(ctx, p);
    // the menu's entry: drawn last (the menu lies above the window), outside the closed menu
    let at = texts
        .iter()
        .rev()
        .find(|(t, r)| t == text && !menu.contains(r.center()))
        .map(|(_, r)| r.center())
        .unwrap_or_else(|| panic!("{text:?} in the menu: {:?}", texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>()));
    click(ctx, p, at);
}

fn song(dir: &std::path::Path) -> String {
    let path = realhires::paths::abspath(&dir.join("01 Tone.flac").to_string_lossy());
    let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=8000:duration=30", "-metadata", "title=Tone", &path];
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    path
}

/// What player.json holds now.
fn saved() -> playerstate::PlayerState {
    playerstate::load(None)
}

fn paired(key: &str) -> Option<String> {
    saved().device_eq.get(key).cloned()
}

#[test]
fn the_equalizer_follows_the_output_device_and_its_kind_214() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-deviceeq214-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let tone = song(&music);
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    cfg.output_device = "Studio Headphones".into();
    realhires::settings::save(&cfg, None).unwrap();
    {
        // the player's own equalizer: Rock
        let mut st = playerstate::load(None);
        st.eq.enabled = true;
        st.eq.apply_preset("Rock");
        playerstate::save(&st, None).unwrap();
    }
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg.clone(), vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.library_updating());
    settle(&ctx, &mut p);
    assert_eq!(p.state.eq.preset, "Rock", "nothing paired: the player's own equalizer");
    assert!(p.state.eq_paired.is_empty());

    // ---- the Equalizer window: the output device, and its menu
    p.eq_open = true;
    let texts = settle(&ctx, &mut p);
    let has = |texts: &[(String, Rect)], t: &str| texts.iter().any(|(s, _)| s.starts_with(t));
    for t in ["Output device", "Studio Headphones", "Preset for this device", "Preset for all Headphones", "A preset paired here is used"] {
        assert!(has(&texts, t), "{t:?} in the Equalizer window: {:?}", texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>());
    }
    pick(&ctx, &mut p, "device", "Bass Boost");
    run_until(&ctx, &mut p, "the paired preset", |p| p.state.eq.preset == "Bass Boost");
    assert!(p.state.eq.enabled);
    assert_eq!(p.state.eq_paired, "device:Studio Headphones");
    assert_eq!(paired("device:Studio Headphones").as_deref(), Some("builtin:Bass Boost"), "kept in player.json");
    assert_eq!(saved().eq.preset, "Rock", "the player's own equalizer is kept as it was");
    assert!(has(&settle(&ctx, &mut p), "This device's paired preset is in use."));

    // ---- a change by hand lasts until the output device changes
    p.state.eq.apply_preset("Jazz");
    p.set_eq();
    settle(&ctx, &mut p);
    assert_eq!(p.state.eq.preset, "Jazz", "a change by hand stays");
    assert_eq!(paired("device:Studio Headphones").as_deref(), Some("builtin:Bass Boost"), "and never changes the pairing");
    p.change_settings(|c| c.output_device = "Office Monitor".into());
    settle(&ctx, &mut p);
    assert_eq!(p.state.eq.preset, "Rock", "a device without a pairing: the player's own equalizer again");
    assert!(p.state.eq_paired.is_empty());
    p.change_settings(|c| c.output_device = "Studio Headphones".into());
    settle(&ctx, &mut p);
    assert_eq!(p.state.eq.preset, "Bass Boost", "the paired preset again, the change by hand is gone");

    // ---- a kind of device, beaten by a device's own pairing
    p.change_settings(|c| c.output_device = "Kitchen Speakers".into());
    let texts = settle(&ctx, &mut p);
    assert!(has(&texts, "Preset for all Speakers"));
    assert!(has(&texts, "Other paired devices (1)"), "the headphones' pairing is listed");
    pick(&ctx, &mut p, "kind", "Off");
    run_until(&ctx, &mut p, "the kind's pairing", |p| p.state.eq_paired == "kind:Speakers");
    assert!(!p.state.eq.enabled, "Off: no equalizer for every speaker");
    assert_eq!(paired("kind:Speakers").as_deref(), Some("off"));
    assert!(has(&settle(&ctx, &mut p), "The preset paired with all Speakers is in use."));
    p.change_settings(|c| c.output_device = "Patio Speakers".into());
    settle(&ctx, &mut p);
    assert_eq!(p.state.eq_paired, "kind:Speakers", "another speaker: its kind's pairing");
    pick(&ctx, &mut p, "device", "Treble Boost");
    run_until(&ctx, &mut p, "the device's own pairing", |p| p.state.eq_paired == "device:Patio Speakers");
    assert_eq!(p.state.eq.preset, "Treble Boost", "a device's own pairing beats its kind's");
    assert!(p.state.eq.enabled);

    // ---- a song with an equalizer of its own: the device's preset wins by default
    p.change_settings(|c| c.output_device = "Studio Headphones".into());
    assert!(p.state.set_song_eq(std::slice::from_ref(&tone), "builtin:Classical"));
    p.play_list(vec![tone.clone()], None, "Tone");
    run_until(&ctx, &mut p, "the song", |p| p.now.as_ref().is_some_and(|n| n.active));
    settle(&ctx, &mut p);
    assert_eq!(p.state.eq.preset, "Bass Boost");
    assert_eq!(p.engine.song_eq_of(&tone), None, "the song's own equalizer is not sent while the device's preset is in use");
    assert_eq!(p.state.song_eq_heard(&tone), "", "it plays with the device's preset");
    p.change_settings(|c| c.device_eq_wins = WINS[1].into());
    settle(&ctx, &mut p);
    assert!(p.engine.song_eq_of(&tone).is_some_and(|s| s.is_some_and(|s| s.preset == "Classical")), "the song's own wins now");
    assert_eq!(p.state.song_eq_heard(&tone), "builtin:Classical");
    assert_eq!(p.state.eq.preset, "Bass Boost", "and the device's preset plays the other songs");
    p.change_settings(|c| c.device_eq_wins = WINS[0].into());
    settle(&ctx, &mut p);
    assert_eq!(p.engine.song_eq_of(&tone), None);
    p.change_settings(|c| c.output_device = "Office Monitor".into());
    settle(&ctx, &mut p);
    assert!(p.engine.song_eq_of(&tone).is_some(), "no pairing in use: the song's own equalizer plays again");

    // ---- the next launch: the paired preset again
    p.change_settings(|c| c.output_device = "Studio Headphones".into());
    settle(&ctx, &mut p);
    p.state.eq.apply_preset("Pop");
    p.set_eq();
    settle(&ctx, &mut p);
    p.on_exit();
    drop(p);
    assert_eq!(saved().eq.preset, "Rock", "a hand change while paired is not saved as the player's own");
    let cfg = realhires::settings::load(None);
    assert_eq!(cfg.output_device, "Studio Headphones");
    let mut p = Player::new(&ctx, cfg, vec![]);
    settle(&ctx, &mut p);
    assert_eq!(p.state.eq.preset, "Bass Boost", "the next launch plays with the paired preset");

    // ---- Remove under Other paired devices
    p.eq_open = true;
    settle(&ctx, &mut p);
    let header = settle(&ctx, &mut p).into_iter().find(|(t, _)| t.starts_with("Other paired devices (2)")).expect("the other pairings").1;
    click(&ctx, &mut p, header.center());
    let texts = settle(&ctx, &mut p);
    assert!(has(&texts, "All Speakers · Off"), "{:?}", texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>());
    assert!(has(&texts, "Patio Speakers · Treble Boost"));
    let remove = rect_of(&p, "remove:kind:Speakers").center();
    click(&ctx, &mut p, remove);
    settle(&ctx, &mut p);
    assert!(!p.state.device_eq.contains_key("kind:Speakers"));
    assert_eq!(paired("kind:Speakers"), None, "removed from player.json");
    assert_eq!(p.state.device_eq.len(), 2);

    // ---- in Japanese: translated, and the window holds its content
    i18n::set_thread_language("日本語");
    p.change_settings(|c| c.language = "日本語".into());
    i18n::set_thread_language("日本語");
    let texts = settle(&ctx, &mut p);
    for t in ["Output device", "Preset for this device", "Preset for all {kind}"] {
        let ja = i18n::tr(t);
        assert_ne!(ja, t, "{t:?} has Japanese");
        let head = ja.split('{').next().unwrap();
        assert!(has(&texts, head), "{head:?} shown: {:?}", texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>());
    }
    for k in deviceeq::KINDS.iter().chain(WINS.iter()) {
        assert_ne!(i18n::tr(k), *k, "{k:?} has Japanese");
    }
    let (outer, content) = p.eq_rects.expect("the Equalizer window");
    assert!(outer.expand(0.5).contains_rect(content), "the content {content:?} runs past the window {outer:?}");
    assert!(outer.right() <= W && outer.bottom() <= H, "the window fits the screen: {outer:?}");
    p.on_exit();
    drop(p);
    i18n::set_thread_language("en");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Android 1.4.0 (the user's report of 2026-12-16, "Why output unknown?"): with nothing paired,
/// the Equalizer page (a phone's EQ tab) asks for the system's output device as the window does,
/// so its "Output device" row names it instead of "Not known yet".
#[test]
fn the_equalizer_page_asks_for_the_output_device_140() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-deviceeq132-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, Settings::default(), vec![]);
    settle(&ctx, &mut p);
    assert!(p.state.device_eq.is_empty() && p.scanner.cfg.output_device.is_empty());
    assert!(!p.default_device_asked(), "nothing paired and no Equalizer shown: nothing to ask");
    p.go(crate::player::Page::Equalizer);
    let texts = settle(&ctx, &mut p);
    assert!(p.default_device_asked(), "the Equalizer page asks for the output device");
    assert!(texts.iter().any(|(t, _)| t == "Output device"), "{:?}", texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>());
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
