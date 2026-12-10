//! 2.27 (issue #13 item 3b): the Burn Audio CD window (`burnwin.rs`; the tests, Rust app
//! only), headlessly in a 1024 x 768 window like the CI runners' screens, with a simulated
//! drive holding a blank disc.  Three songs of the library (one of them 96 kHz, 24-bit) are
//! put in another order and burned without gaps; the disc that comes out has them as three
//! tracks of whole sectors (each at least 4 seconds), the window then says the disc is not
//! blank, a disc too small for the songs is refused until songs are taken out, and Esc
//! closes it.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::cdburn::{self, Gap, Media};
use realhires::cdrip;
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate, probe};

use crate::burnwin::Stage;
use crate::player::Player;

fn isolate(tmp: &Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var("REALHIRES_LOGS", tmp.join("logs"));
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

/// A few frames, so a window just opened has its size (egui measures it in the first ones).
fn settle(ctx: &egui::Context, p: &mut Player) {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
}

/// A 2-second song of the album "Desk Album".
fn song(dir: &Path, name: &str, title: &str, n: u32, args: &[&str]) -> String {
    let path = realhires::paths::abspath(&dir.join(name).to_string_lossy());
    let meta = [format!("title={title}"), "artist=Desk Band".into(), "album=Desk Album".into(), format!("track={n}")];
    let mut a: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-ac", "2"];
    for m in &meta {
        a.extend(["-metadata", m.as_str()]);
    }
    a.extend(args);
    a.push(&path);
    assert!(Command::new(probe::tool("ffmpeg")).args(&a).status().unwrap().success());
    path
}

fn titles(p: &Player) -> Vec<String> {
    p.burn_win.as_ref().unwrap().songs.iter().map(|s| s.title.clone()).collect()
}

#[test]
fn songs_are_burned_to_a_simulated_cd_227() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    if Command::new(probe::tool("ffmpeg")).arg("-version").output().is_err() {
        eprintln!("no FFmpeg: skipped");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("rhr-burn227-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let one = song(&music, "01 One.flac", "One", 1, &["-ar", "44100", "-sample_fmt", "s16"]);
    let two = song(&music, "02 Two.flac", "Two", 2, &["-ar", "96000", "-sample_fmt", "s32"]);
    let three = song(&music, "03 Three.flac", "Three", 3, &["-ar", "44100", "-sample_fmt", "s16"]);
    let drive_dir = tmp.join("drive");
    std::fs::create_dir_all(&drive_dir).unwrap();
    std::fs::write(drive_dir.join("drive.txt"), "DESKDRV\nCD-RW DESK-27\n").unwrap();
    std::fs::write(drive_dir.join("blank.txt"), "").unwrap();
    std::env::set_var(cdrip::SIM_ENV, &drive_dir);

    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());

    // ---- opened with the album's songs: the drive holds a blank disc
    p.burn_songs(&ctx, &[one.clone(), two.clone(), three.clone()], "Desk Album".into());
    run_until(&ctx, &mut p, "the disc's answer", |p| p.burn_win.as_ref().is_some_and(|w| w.media.is_some()));
    {
        let w = p.burn_win.as_ref().unwrap();
        assert_eq!(w.drives.len(), 1);
        assert_eq!(w.media, Some(Ok(Media::Recordable(None))));
        assert_eq!(w.media_line(), "A blank CD is in the drive.");
        assert_eq!(w.songs[1].artist, "Desk Band");
        assert!((w.songs[1].seconds - 2.0).abs() < 0.1, "{}", w.songs[1].seconds);
        assert_eq!(w.gap, Gap::TwoSeconds);
        assert_eq!(w.problem(), None);
    }
    assert_eq!(titles(&p), ["One", "Two", "Three"]);

    // ---- the third song moved up; no gaps; Burn
    {
        let w = p.burn_win.as_mut().unwrap();
        w.selected = Some(2);
        w.move_selected(-1);
        w.gap = Gap::None;
    }
    assert_eq!(titles(&p), ["One", "Three", "Two"]);
    settle(&ctx, &mut p);
    let at = p.burn_win.as_ref().unwrap().burn_rect.center();
    assert!(at.y < 768.0, "the Burn button is on the screen");
    click(&ctx, &mut p, at);
    run_until(&ctx, &mut p, "the burn", |p| p.burn_win.as_ref().is_some_and(|w| w.stage == Stage::Done));
    assert_eq!(p.burn_win.as_ref().unwrap().status_line(), "The CD is ready.");
    assert!(!drive_dir.join("blank.txt").exists(), "the disc is not blank any more");

    // the disc: three tracks of 4 seconds (the shortest a track may be), without gaps
    let drive = cdrip::drives().remove(0);
    let toc = cdrip::open(&drive).and_then(|mut d| d.toc()).expect("the disc reads");
    assert_eq!(toc.audio_count(), 3);
    let spans: Vec<(u32, u32)> = (0..3).map(|k| toc.span(k)).collect();
    assert_eq!(spans, [(0, 300), (300, 600), (600, 900)]);
    // the song made CD audio: track 2 is "Three", the same 16-bit samples
    let pcm = std::fs::read(drive_dir.join("disc.pcm")).unwrap();
    assert_eq!(pcm.len(), 900 * 2352);
    let first: Vec<i16> = pcm[..2352].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    let second: Vec<i16> = pcm[300 * 2352..301 * 2352].chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    assert!(first.iter().any(|s| *s != 0), "the first track has the song");
    assert_eq!(first, second, "tracks 1 and 2 are the same 16-bit sine");

    // ---- the window looks again: the disc is not blank
    run_until(&ctx, &mut p, "the disc looked at again", |p| {
        p.burn_win.as_ref().is_some_and(|w| w.media == Some(Ok(Media::NotBlank)))
    });
    assert_eq!(p.burn_win.as_ref().unwrap().media_line(), cdburn::NOT_BLANK);
    assert_eq!(p.burn_win.as_ref().unwrap().problem().as_deref(), Some(cdburn::NOT_BLANK));

    // ---- a disc that holds 500 sectors: the songs (900) are too long until two are taken out
    for f in ["disc.toc", "disc.pcm"] {
        std::fs::remove_file(drive_dir.join(f)).unwrap();
    }
    std::fs::write(drive_dir.join("blank.txt"), "500").unwrap();
    settle(&ctx, &mut p);
    let at = p.burn_win.as_ref().unwrap().look_rect.center();
    click(&ctx, &mut p, at);
    run_until(&ctx, &mut p, "the small disc", |p| {
        p.burn_win.as_ref().is_some_and(|w| w.media == Some(Ok(Media::Recordable(Some(500)))))
    });
    {
        let w = p.burn_win.as_mut().unwrap();
        assert_eq!(w.media_line(), "A blank CD that holds 0:06.");
        assert_eq!(w.problem().as_deref(), Some(cdburn::TOO_LONG));
        w.selected = Some(0);
        w.remove_selected();
        assert_eq!(w.problem().as_deref(), Some(cdburn::TOO_LONG));
        w.remove_selected();
        assert_eq!(w.problem(), None);
    }
    assert_eq!(titles(&p), ["Two"]);

    // ---- Esc closes it
    run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    run(&ctx, &mut p, vec![]);
    assert!(p.burn_win.is_none(), "Esc closes the window");

    std::env::remove_var(cdrip::SIM_ENV);
}
