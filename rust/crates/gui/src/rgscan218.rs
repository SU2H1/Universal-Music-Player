//! 2.18 (issue #13 item 5): the ReplayGain Scan window (`rgscanwin.rs`; the tests, Rust app
//! only), headlessly in a 1024 x 768 window like the CI runners' screens: it measures an
//! album's songs and a song without an album, shows their gains, works the album gain out
//! again for "All these songs as one album", writes them into the files with Write to
//! Files (the library reads the songs again), removes them with Remove ReplayGain Tags,
//! and closes with Esc.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::musiclib::Track;
use realhires::replaygain;
use realhires::rgscan;
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::Player;
use crate::rgscanwin::{Stage, Status};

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

/// A song made with FFmpeg: a tone at `volume` dB, with an album or none.
fn song(dir: &std::path::Path, name: &str, title: &str, album: &str, volume: f64) -> String {
    let path = realhires::paths::abspath(&dir.join(name).to_string_lossy());
    let src = format!("sine=frequency=440:sample_rate=44100:duration=4,volume={volume}dB");
    let meta = [format!("title={title}"), "artist=Desk Band".into(), format!("album={album}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src, "-ac", "2"];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&path);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    path
}

fn rows_status(p: &Player) -> Vec<Status> {
    p.rg_scan.as_ref().map(|w| w.rows.iter().map(|r| r.status.clone()).collect()).unwrap_or_default()
}

#[test]
fn the_scanner_measures_writes_and_removes_replaygain_218() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-rgscan218-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let loud = song(&music, "01 Loud.flac", "Loud", "Desk Album", -3.0);
    let quiet = song(&music, "02 Quiet.m4a", "Quiet", "Desk Album", -20.0);
    let alone = song(&music, "Alone.wav", "Alone", "", -10.0);
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());

    // ---- opened for the three songs: each is measured, the album's two share an album gain
    let paths = vec![loud.clone(), quiet.clone(), alone.clone(), "http://192.168.1.2:52100/media/x.flac".to_string()];
    p.replaygain_scan(&paths, "Three songs".into());
    let w = p.rg_scan.as_ref().expect("the window opened");
    assert_eq!(w.rows.len(), 3, "another computer's song is left out");
    run_until(&ctx, &mut p, "the measurements", |p| p.rg_scan.as_ref().is_some_and(|w| w.stage == Stage::Ready));
    assert!(rows_status(&p).iter().all(|s| *s == Status::Measured), "{:?}", rows_status(&p));
    let w = p.rg_scan.as_ref().unwrap();
    let at = |path: &str| w.rows.iter().position(|r| r.track.path == path).unwrap();
    let (il, iq, ia) = (at(&loud), at(&quiet), at(&alone));
    let (gl, gq, ga) = (w.plan[il].unwrap(), w.plan[iq].unwrap(), w.plan[ia].unwrap());
    assert!(gq.track_gain - gl.track_gain > 15.0, "the quiet song is raised more: {gl:?} {gq:?}");
    assert_eq!(gl.album_gain, gq.album_gain);
    assert!(gl.album_gain.unwrap() < gq.track_gain && gl.album_gain.unwrap() > gl.track_gain);
    assert_eq!(ga.album_gain, None, "a song without an album has no album gain");
    assert!(w.status_line().starts_with("Measured 3 songs."), "{}", w.status_line());

    // ---- all these songs as one album: the album gain is worked out again at once
    p.rg_scan.as_mut().unwrap().one_album = true;
    run(&ctx, &mut p, vec![]);
    let w = p.rg_scan.as_ref().unwrap();
    let album = w.plan[ia].unwrap().album_gain;
    assert!(album.is_some() && w.plan.iter().all(|g| g.unwrap().album_gain == album));
    p.rg_scan.as_mut().unwrap().one_album = false;
    run(&ctx, &mut p, vec![]);

    // ---- Write to Files: the tags read back as the gains shown, and the library reads the songs again
    let write = p.rg_scan.as_ref().unwrap().write_rect.center();
    click(&ctx, &mut p, write);
    run_until(&ctx, &mut p, "the writing", |p| p.rg_scan.as_ref().is_some_and(|w| w.stage == Stage::Done));
    assert!(rows_status(&p).iter().all(|s| *s == Status::Written), "{:?}", rows_status(&p));
    for (path, g) in [(&loud, gl), (&quiet, gq), (&alone, ga)] {
        let tags = replaygain::read_tags(path);
        assert!(rgscan::same_gains(&tags, &rgscan::expected(path, Some(&g))), "{path}: {tags:?}");
    }
    assert_eq!(p.rg_scan.as_ref().unwrap().status_line(), "ReplayGain was written into 3 songs.");
    run_until(&ctx, &mut p, "the library read again", |p| {
        !p.library_updating() && p.lib.tracks.iter().all(|t: &Track| realhires::store::stat(&t.path).is_ok_and(|(size, _)| size == t.size))
    });

    // ---- Remove ReplayGain Tags: every song loses them
    let remove = p.rg_scan.as_ref().unwrap().remove_rect.center();
    click(&ctx, &mut p, remove);
    run_until(&ctx, &mut p, "the removal", |p| p.rg_scan.as_ref().is_some_and(|w| w.stage == Stage::Done && w.removed));
    assert!(rows_status(&p).iter().all(|s| *s == Status::Removed), "{:?}", rows_status(&p));
    assert!([&loud, &quiet, &alone].iter().all(|path| !replaygain::read_tags(path).any()));

    // ---- a second window is not opened beside the first; Esc closes it
    p.replaygain_scan(&[loud.clone()], "One".into());
    assert_eq!(p.rg_scan.as_ref().unwrap().rows.len(), 3);
    run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    run(&ctx, &mut p, vec![]);
    assert!(p.rg_scan.is_none(), "Esc closes the window");

    // ---- the whole library from Settings → Playback
    p.replaygain_scan_library();
    assert_eq!(p.rg_scan.as_ref().map(|w| w.rows.len()), Some(3));
    p.rg_scan = None;
    let _ = std::fs::remove_dir_all(&tmp);
}
