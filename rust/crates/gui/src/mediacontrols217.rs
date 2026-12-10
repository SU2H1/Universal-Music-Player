//! 2.17: what plays, told to the system's media controls (`mediacontrols.rs`; the tests, Rust
//! app only), headlessly in a 1024 x 768 window like the CI runners' screens.  The tests never
//! register with the system: they read what it would be told (`MediaControls::last`) and
//! press its buttons with `press()`.

use egui::{pos2, vec2, Rect};
use realhires::musiclib::Track;
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::mediacontrols::{Asked, Shown, State};
use crate::player::{Page, Player};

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

fn run(ctx: &egui::Context, p: &mut Player) {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))), ..Default::default() };
    ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}: {:?}", p.media.last);
        run(ctx, p);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn song(dir: &std::path::Path, n: usize, title: &str) -> Track {
    let path = realhires::paths::abspath(&dir.join(format!("0{n} {title}.flac")).to_string_lossy());
    let src = format!("sine=frequency={}:sample_rate=8000:duration=30", 300 + 60 * n);
    let meta = [format!("title={title}"), "artist=Desk Band".into(), "album=Desk Album".into(), format!("track={n}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&path);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    Track { path, title: title.into(), ..Default::default() }
}

/// What the system was told last.
fn shown(p: &Player) -> Shown {
    p.media.last.as_ref().map(|(s, _)| s.clone()).unwrap_or_default()
}

fn title(p: &Player) -> String {
    shown(p).song.map(|s| s.title).unwrap_or_default()
}

#[test]
fn the_system_shows_what_plays_and_its_buttons_control_it_217() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-media217-{}", std::process::id()));
    isolate(&tmp);
    let album = tmp.join("Music").join("Desk Album");
    std::fs::create_dir_all(&album).unwrap();
    // a folder picture, so the album has a cover
    assert!(Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1", &album.join("folder.png").to_string_lossy()])
        .status()
        .unwrap()
        .success());
    let songs: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&album, i + 1, t)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());
    assert!(!p.media.attached(), "tests never register with the system");

    // ---- nothing plays: stopped, no song
    run(&ctx, &mut p);
    assert_eq!(shown(&p), Shown::default());
    let told = p.media.told;

    // ---- the system's Play starts the page's songs; the song, its tags, length and cover
    p.go(Page::AllSongs);
    run(&ctx, &mut p);
    p.media.press(Asked::Play);
    run_until(&ctx, &mut p, "the song", |p| shown(p).state == State::Playing && !title(p).is_empty());
    let s = shown(&p).song.unwrap();
    assert_eq!((s.artist.as_str(), s.album.as_str()), ("Desk Band", "Desk Album"));
    assert!((s.length - 30.0).abs() < 0.5, "{}", s.length);
    assert!(p.media.told.0 > told.0);
    run_until(&ctx, &mut p, "the cover", |p| shown(p).song.is_some_and(|s| s.cover.is_some_and(|c| c.is_file())));

    // ---- told only what changes: not every frame
    let told = p.media.told;
    for _ in 0..20 {
        run(&ctx, &mut p);
    }
    assert_eq!(p.media.told, told, "nothing changed");

    // ---- Pause, Play, Toggle, Stop
    p.media.press(Asked::Pause);
    run_until(&ctx, &mut p, "the pause", |p| !p.is_playing() && shown(p).state == State::Paused);
    p.media.press(Asked::Pause);
    run(&ctx, &mut p);
    assert!(!p.is_playing(), "Pause again leaves it paused");
    p.media.press(Asked::Play);
    run_until(&ctx, &mut p, "playing again", |p| p.is_playing() && shown(p).state == State::Playing);
    p.media.press(Asked::Toggle);
    run_until(&ctx, &mut p, "the toggle", |p| !p.is_playing());
    p.media.press(Asked::Toggle);
    run_until(&ctx, &mut p, "the toggle back", |p| p.is_playing());

    // ---- seeking: to a position, and by a step; the system is told the new position
    p.media.press(Asked::SetPosition(20.0));
    run_until(&ctx, &mut p, "the seek", |p| p.engine.position().is_some_and(|x| x >= 19.9) && shown(p).position >= 19.9);
    p.media.press(Asked::SeekBy(-10.0));
    run_until(&ctx, &mut p, "the step back", |p| p.engine.position().is_some_and(|x| x < 15.0) && shown(p).position < 15.0);

    // ---- Next and Previous
    let first = title(&p);
    p.media.press(Asked::Next);
    run_until(&ctx, &mut p, "the next song", |p| !title(p).is_empty() && title(p) != first);
    let second = title(&p);
    p.media.press(Asked::Previous);
    run_until(&ctx, &mut p, "the song before", |p| title(p) == first);
    assert_ne!(second, first);

    // ---- the volume
    p.media.press(Asked::SetVolume(0.4));
    run_until(&ctx, &mut p, "the volume", |p| (p.state.volume - 0.4).abs() < 1e-9);

    // ---- the songs end: stopped
    p.media.press(Asked::Stop);
    run_until(&ctx, &mut p, "the stop", |p| !p.is_playing() && shown(p).state != State::Playing);
    let _ = songs;
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
