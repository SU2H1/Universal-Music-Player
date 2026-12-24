//! 2.50.2 (the user's report of 2026-12-24, "Song not playing for a reason") in the egui player
//! (the tests; Rust app only), headlessly on the null backend:
//!
//! * The output device chosen in Settings isn't connected: the song plays on the system's default
//!   device, the LCD and the log say so, once, Playback info's Device row names both, and the
//!   equalizer paired with the device that really plays is used.
//! * Once the chosen device is connected, the next song plays on it, and the LCD says that too.
//! * A TV stays at one rate, and the Resampling row says why.
//! * All of it in Japanese.

use realhires::settings::Settings;
use realhires::{applog, i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::audio::TestDevice;
use crate::player::Player;

fn frame(ctx: &egui::Context, p: &mut Player) {
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 768.0));
    let raw = egui::RawInput { screen_rect: Some(rect), ..Default::default() };
    ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
}

fn wait(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}: {:?} {:?}", p.engine.info(), p.lcd_note);
        frame(ctx, p);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The text of a row of Playback info's Output section.
fn row(p: &Player, label: &str) -> String {
    let rows = crate::audioinfo::output_rows(p.engine.info().as_ref(), &p.state, &p.scanner.cfg);
    rows.into_iter().find(|(l, _)| *l == i18n::tr(label)).unwrap_or_else(|| panic!("no row {label:?}")).1
}

#[test]
fn a_missing_output_device_and_a_tv_are_explained_2502() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-output-2502-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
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
    applog::use_folder(Some(tmp.join("logs")));
    let path = realhires::paths::abspath(&music.join("01 Tone.flac").to_string_lossy());
    let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100:duration=30", "-metadata", "title=Tone", &path];
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.output_device = "Bluetooth Speaker".into();
    realhires::settings::save(&cfg, None).unwrap();
    {
        let mut st = playerstate::load(None);
        st.device_eq.insert("device:Living Room TV".into(), "builtin:Bass Boost".into());
        st.device_eq.insert("device:Bluetooth Speaker".into(), "builtin:Rock".into());
        playerstate::save(&st, None).unwrap();
    }
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    wait(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.library_updating());

    // ---- not connected: the TV, the system's default, plays
    let tv = TestDevice { name: "Living Room TV".into(), steady: 48_000, rates: vec![44_100, 48_000], ..Default::default() };
    p.engine.set_test_device(tv.clone());
    let missing = "Bluetooth Speaker isn't connected, so Living Room TV is used.";
    p.play_path(&path);
    wait(&ctx, &mut p, "the note", |p| p.lcd_note.is_some());
    let (text, _, entry) = p.lcd_note.clone().unwrap();
    assert_eq!(text, missing);
    let logged = "The output device chosen in Settings, Bluetooth Speaker, isn't connected, so the sound goes to Living Room TV.";
    assert!(applog::read_entries(&tmp.join("logs"), 100, |_| true).iter().any(|e| e.time == entry && e.message == logged), "{entry}");
    assert_eq!(row(&p, "Device"), "Living Room TV. Bluetooth Speaker isn't connected.");
    wait(&ctx, &mut p, "the TV's paired preset", |p| p.state.eq.preset == "Bass Boost");
    wait(&ctx, &mut p, "the song's sound", |p| p.engine.position().is_some_and(|s| s > 0.0));
    let resampling = row(&p, "Resampling");
    let why = "A TV or monitor stays at one sample rate, because changing it between songs can leave it without sound.";
    assert!(resampling.starts_with("From 44.1 kHz to 48 kHz (") && resampling.ends_with(why), "{resampling}");
    i18n::set_thread_language("日本語");
    assert_eq!(row(&p, "Device"), "Living Room TV。Bluetooth Speakerが接続されていません。");
    let resampling = row(&p, "Resampling");
    assert!(resampling.contains(i18n::tr(why)) && !resampling.contains("TV"), "{resampling}");
    i18n::set_thread_language("English");
    p.lcd_note = None;
    p.play_path(&path);
    for _ in 0..5 {
        frame(&ctx, &mut p);
    }
    assert!(p.lcd_note.is_none(), "said once: {:?}", p.lcd_note);

    // ---- connected again: the next song plays on it
    p.engine.set_test_device(TestDevice { connected: vec!["Bluetooth Speaker".into()], ..tv.clone() });
    p.play_path(&path);
    wait(&ctx, &mut p, "the second note", |p| p.lcd_note.is_some());
    assert_eq!(p.lcd_note.as_ref().unwrap().0, "The sound goes to Bluetooth Speaker again.");
    assert_eq!(row(&p, "Device"), "Bluetooth Speaker");
    wait(&ctx, &mut p, "the speaker's paired preset", |p| p.state.eq.preset == "Rock");

    // ---- and in Japanese
    i18n::set_thread_language("日本語");
    p.lcd_note = None;
    p.engine.set_test_device(tv);
    p.play_path(&path);
    wait(&ctx, &mut p, "the note in Japanese", |p| p.lcd_note.is_some());
    assert_eq!(p.lcd_note.as_ref().unwrap().0, "Bluetooth Speakerが接続されていないため、Living Room TVを使います。");
    i18n::set_thread_language("English");

    p.on_exit();
    drop(p);
    applog::use_folder(None);
    let _ = std::fs::remove_dir_all(&tmp);
}
