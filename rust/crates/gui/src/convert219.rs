//! 2.19 (issue #13 item 4): the Convert window (`convertwin.rs`; the tests, Rust app only),
//! headlessly in a 1024 x 768 window like the CI runners' screens: it converts a 24-bit and
//! a 16-bit song to FLAC into a "Converted" folder beside them (each keeps its bit depth, the
//! library takes the new files in), converts them again with a command-line encoder that
//! reads the WAV from its standard input (FFmpeg plays the encoder; the names get " (2)" and
//! the app writes the tags), keeps the encoder and the format in player.json, says why an
//! encoder whose program is missing converted nothing, and closes with Esc.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{convert, i18n, musiclib, playerstate, probe};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::convertwin::{save_encoder, EncoderForm, Stage, Status};
use crate::player::Player;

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

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))), events, ..Default::default() };
    ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    run(ctx, p, vec![Event::PointerMoved(pos2(5.0, 763.0))]);
}

fn song(dir: &std::path::Path, name: &str, title: &str, args: &[&str]) -> String {
    let path = realhires::paths::abspath(&dir.join(name).to_string_lossy());
    let meta = [format!("title={title}"), "artist=Desk Band".into(), "album=Desk Album".into()];
    let mut a: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-ac", "2"];
    for m in &meta {
        a.extend(["-metadata", m.as_str()]);
    }
    a.extend(args);
    a.push(&path);
    assert!(Command::new(probe::tool("ffmpeg")).args(&a).status().unwrap().success());
    path
}

fn statuses(p: &Player) -> Vec<Status> {
    p.convert_win.as_ref().map(|w| w.rows.iter().map(|r| r.status.clone()).collect()).unwrap_or_default()
}

fn convert_now(ctx: &egui::Context, p: &mut Player, what: &str) {
    run(ctx, p, vec![]);
    let at = p.convert_win.as_ref().unwrap().convert_rect.center();
    click(ctx, p, at);
    run_until(ctx, p, what, |p| p.convert_win.as_ref().is_some_and(|w| w.stage == Stage::Done));
}

#[test]
fn the_converter_converts_with_ffmpeg_and_a_command_line_encoder_219() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-convert219-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let hires = song(&music, "01 Hi.flac", "Hi", &["-ar", "48000", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]);
    let cd = song(&music, "02 Cd.wav", "Cd", &["-ar", "44100", "-c:a", "pcm_s16le"]);
    let before = (std::fs::read(&hires).unwrap(), std::fs::read(&cd).unwrap());
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 2 && !p.library_updating());

    // ---- opened for the two songs (another computer's song is left out); FLAC to start with
    let paths = vec![hires.clone(), cd.clone(), "http://192.168.1.2:52100/media/x.flac".to_string()];
    p.convert_songs(&paths, "Two songs".into());
    let w = p.convert_win.as_ref().expect("the window opened");
    assert_eq!(w.rows.len(), 2);
    assert_eq!(w.format, "FLAC");
    let out = music.join("Converted");
    assert_eq!(std::path::Path::new(&w.folder), out.as_path(), "a Converted folder beside the songs");
    assert_eq!(w.status_line(), "2 songs to convert to FLAC.");

    // ---- Convert: each keeps its bit depth, and the library takes the new files in
    convert_now(&ctx, &mut p, "the FLAC conversion");
    let flac1 = out.join("01 Hi.flac").to_string_lossy().into_owned();
    let flac2 = out.join("02 Cd.flac").to_string_lossy().into_owned();
    assert_eq!(statuses(&p), vec![Status::Converted(flac1.clone(), String::new()), Status::Converted(flac2.clone(), String::new())]);
    assert_eq!(probe::probe(&flac1).unwrap().claimed_bits, Some(24));
    assert_eq!(probe::probe(&flac2).unwrap().claimed_bits, Some(16));
    assert_eq!(p.convert_win.as_ref().unwrap().status_line(), "2 songs were converted.");
    run_until(&ctx, &mut p, "the library taking the new files in", |p| p.lib.tracks.len() == 4 && !p.library_updating());

    // ---- a command-line encoder: checked, kept in player.json, chosen
    let mut form = EncoderForm { bits: 24, ..Default::default() };
    form.preset(4); // flac (level 8): its parameters, extension and bits
    assert_eq!((form.ext.as_str(), form.bits), ("flac", 24));
    form.name = "FLAC".into();
    form.program = probe::tool("ffmpeg").to_string_lossy().into_owned();
    form.params = "-v error -i - -c:a flac %d".into();
    assert!(save_encoder(&mut p.state.encoders, &form).is_err(), "the name of a built-in is taken");
    form.name = "Piped FFmpeg".into();
    form.params = "-v error -i -".into();
    assert_eq!(save_encoder(&mut p.state.encoders, &form), Err(convert::NO_DEST.to_string()));
    form.params = "-v error -i - -c:a flac %d".into();
    save_encoder(&mut p.state.encoders, &form).unwrap();
    {
        let w = p.convert_win.as_mut().unwrap();
        w.format = "Piped FFmpeg".into();
    }
    p.state.convert_format = "Piped FFmpeg".into();
    p.save_state();
    let saved = playerstate::load(None);
    assert_eq!(saved.encoders.len(), 1);
    assert_eq!(saved.convert_format, "Piped FFmpeg");

    // ---- converted again through its standard input: new names, the tags written by the app
    convert_now(&ctx, &mut p, "the command-line conversion");
    let again = out.join("01 Hi (2).flac").to_string_lossy().into_owned();
    assert_eq!(statuses(&p)[0], Status::Converted(again.clone(), String::new()));
    let info = probe::probe(&again).unwrap();
    assert_eq!(info.claimed_bits, Some(24), "the encoder got 24-bit WAV");
    assert_eq!(probe::tag(&info.tags, "title"), Some("Hi"));
    assert_eq!(probe::tag(&info.tags, "album"), Some("Desk Album"));

    // ---- an encoder whose program is missing converts nothing and says why
    let mut gone = EncoderForm { bits: 16, ..Default::default() };
    gone.name = "Gone".into();
    gone.program = tmp.join("no-such-encoder").to_string_lossy().into_owned();
    gone.params = "- %d".into();
    gone.ext = "mp3".into();
    save_encoder(&mut p.state.encoders, &gone).unwrap();
    p.convert_win.as_mut().unwrap().format = "Gone".into();
    convert_now(&ctx, &mut p, "the failed conversion");
    assert!(statuses(&p).iter().all(|s| *s == Status::Failed(convert::NOT_FOUND.into())), "{:?}", statuses(&p));
    assert_eq!(p.convert_win.as_ref().unwrap().status_line(), "None of the 2 songs was converted; their rows say why.");
    assert!(!out.join("01 Hi.mp3").exists());
    assert_eq!((std::fs::read(&hires).unwrap(), std::fs::read(&cd).unwrap()), before, "the songs themselves are never changed");

    // ---- a second window is not opened beside the first; Esc closes it
    p.convert_songs(std::slice::from_ref(&hires), "One".into());
    assert_eq!(p.convert_win.as_ref().unwrap().rows.len(), 2);
    run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    run(&ctx, &mut p, vec![]);
    assert!(p.convert_win.is_none(), "Esc closes the window");

    // ---- opened again: the format chosen last
    p.convert_songs(std::slice::from_ref(&hires), "One".into());
    assert_eq!(p.convert_win.as_ref().unwrap().format, "Piped FFmpeg");
    let _ = std::fs::remove_dir_all(&tmp);
}
