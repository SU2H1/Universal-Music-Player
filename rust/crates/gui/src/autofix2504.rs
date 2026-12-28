//! 2.50.4 (the tests; the user's reports: "Made from a lossy file … but displays, Hi-Res Lossless.
//! Why?", "It's been automatically scanned and after scan fix is selected but still shows high
//! res"), headlessly in a 1024 x 768 window: what the player calls a song Quality Check found to
//! be fake, and what the automatic check does with it.

use egui::{pos2, vec2, Event, Rect};
use realhires::fix::{plan_fix, run_fix_in, FixGate};
use realhires::settings::Settings;
use realhires::verdict::{analyze_file, Verdict};
use realhires::{i18n, musiclib, playerstate};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::jobs::JobKind;
use crate::player::{quality_label, Page, Player};

const BACKUPS: &str = "Real-Hi-Res backups";

/// The test's own files (results, settings, library, player state, themes…) in `tmp`.
pub(crate) fn isolate(tmp: &Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
}

/// A 24-bit/48 kHz FLAC that uses all its bits and whose sound ends at 16 kHz as an MP3's does:
/// "Fake lossless", as the user's song.
fn fake_song(dir: &Path, n: usize, title: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{n:02} {title}.flac")).to_string_lossy().into_owned();
    let noise = format!("anoisesrc=d=4:c=pink:r=48000:a=0.3:seed={n}");
    let (title, track) = (format!("title={title}"), format!("track={n}"));
    let args = [
        "-v", "error", "-y", "-f", "lavfi", "-i", &noise, "-af", "firequalizer=gain='if(lt(f,16000),0,-INF)'", "-sample_fmt", "s32",
        "-metadata", &title, "-metadata", &track, "-metadata", "artist=Example", "-metadata", "album=Fakes", &out,
    ];
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// One frame of the window with these events, and the texts it drew.
fn frame(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0)));
    let out = ctx.run_ui(egui::RawInput { screen_rect, events, ..Default::default() }, |ui| p.ui(ui));
    let mut texts = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
    out.drop_without_applying_deltas();
    texts
}

pub(crate) fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}: {}", p.scanner.status);
        frame(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A few frames, then the texts shown.
fn shown(ctx: &egui::Context, p: &mut Player) -> Vec<String> {
    for _ in 0..5 {
        frame(ctx, p, vec![]);
    }
    frame(ctx, p, vec![]).into_iter().map(|t| t.0).collect()
}

fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame(ctx, p, vec![Event::PointerMoved(at)]);
    frame(ctx, p, vec![button(true)]);
    frame(ctx, p, vec![button(false)]);
}

pub(crate) fn label(p: &Player, path: &str) -> String {
    quality_label(p.lib.track(path).expect("the song"))
}

/// The library was read and the check at the start has ended, with what it does afterwards.
/// `can_refresh()`: no scan, listing, look-up or fix runs.  A saved result can arrive while the
/// folder is still being listed, before the scan has begun.
pub(crate) fn checked(p: &Player, songs: usize) -> bool {
    !p.library_updating()
        && !p.check_after_update
        && p.scanner.can_refresh()
        && p.scanner.results.len() == songs
        && p.scanner.fix_due.is_none()
        && !p.scanner.autofix.ended
}

pub(crate) fn settings(music: &Path) -> Settings {
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.scan_library_on_start = true;
    cfg.analyse_moods = false;
    cfg.jobs = 2;
    cfg
}

pub(crate) fn start(cfg: &Settings) -> (egui::Context, Player) {
    realhires::settings::save(cfg, None).unwrap();
    let ctx = egui::Context::default();
    let p = Player::new(&ctx, cfg.clone(), vec![]);
    (ctx, p)
}

#[test]
fn a_fake_song_is_called_fake_and_fixed_by_the_automatic_check() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-autofix2504-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let folder = music.join("Fakes");
    let song = fake_song(&folder, 1, "Made");

    // ---- "Do nothing": the song stays as it is, and is called what it is wherever its quality
    // is shown (it was "Hi-Res Lossless", because its file is 24-bit)
    let mut cfg = settings(&music);
    let (ctx, mut p) = start(&cfg);
    run_until(&ctx, &mut p, "the first check", |p| checked(p, 1));
    assert_eq!(p.scanner.results[&song].verdict, Verdict::FakeLossless, "{:?}", p.scanner.results[&song].reasons);
    assert_eq!(p.lib.track(&song).unwrap().bits, 24);
    assert_eq!(label(&p, &song), "Fake lossless");
    let pal = crate::look::current(&ctx);
    assert_eq!(pal.quality_of(p.lib.track(&song).unwrap()), crate::style::verdict_text(Verdict::FakeLossless, &pal));
    p.play_list(vec![song.clone()], Some(&song), "Fakes");
    p.open_album_of(&song);
    let texts = shown(&ctx, &mut p);
    let count = texts.iter().filter(|t| t.contains("Fake lossless")).count();
    assert!(count >= 2, "the player bar and the album page: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("Hi-Res Lossless")), "{texts:?}");
    p.open_info();
    let texts = shown(&ctx, &mut p);
    assert!(texts.iter().filter(|t| t.contains("Fake lossless")).count() > count, "and Playback info: {texts:?}");
    assert!(!texts.iter().any(|t| t.contains("Hi-Res Lossless")), "{texts:?}");
    p.info = None;
    assert!(!folder.join(BACKUPS).exists() && p.scanner.autofix.note.is_none());
    p.engine.stop();
    p.on_exit();
    drop(p);

    // ---- "Fix them automatically": the next start's check fixes the song it knew already, in
    // the background; the player shows the new file, which is still made from an MP3
    cfg.fix_after_scan = "Fix them automatically".into();
    let (ctx, mut p) = start(&cfg);
    run_until(&ctx, &mut p, "the saved verdict on the badge", |p| label(p, &song) == "Fake lossless");
    run_until(&ctx, &mut p, "the fix in the background", |p| {
        assert!(p.scanner.fix_done.is_none() && p.scanner.confirm.is_none(), "nothing pops up");
        p.scanner.autofix.note.is_some()
    });
    run_until(&ctx, &mut p, "the song read again", |p| checked(p, 1) && p.lib.track(&song).unwrap().bits == 16);
    assert_eq!(label(&p, &song), "Fake lossless");
    assert!(folder.join(BACKUPS).join("01 Made.flac").is_file(), "the original is kept");
    assert_eq!(p.scanner.results[&song].claimed(), "16/48");
    assert!(p.scanner.fix_win.is_none() && p.scanner.summary.is_none());
    // the sidebar says so, and a click tells more
    let texts = frame(&ctx, &mut p, vec![]);
    let row = texts.iter().find(|t| t.0 == "Fake songs fixed: 1").unwrap_or_else(|| panic!("{texts:?}")).1;
    assert!(p.jobs().iter().any(|j| j.kind == JobKind::Fix && j.stop));
    click(&ctx, &mut p, row.center());
    let done = p.scanner.fix_done.take().expect("the pop-up of what was fixed");
    assert_eq!(done.headline, "Fixed 1 file to their real resolution");
    assert!(p.fix_job().is_none());
    p.on_exit();
    drop(p);

    // ---- nothing is left to do at the next start
    let (ctx, mut p) = start(&cfg);
    run_until(&ctx, &mut p, "the third check", |p| checked(p, 1));
    assert!(p.scanner.autofix.note.is_none() && p.scanner.fix_win.is_none() && p.scanner.fix_done.is_none());
    assert_eq!(std::fs::read_dir(folder.join(BACKUPS)).unwrap().count(), 1);

    // ---- a new song is checked and fixed as soon as the library has it
    let new = fake_song(&folder, 2, "New");
    p.update_library();
    run_until(&ctx, &mut p, "the new song's fix", |p| p.scanner.autofix.note.is_some());
    run_until(&ctx, &mut p, "the new song read again", |p| checked(p, 2) && p.lib.track(&new).is_some_and(|t| t.bits == 16));
    assert_eq!(label(&p, &new), "Fake lossless");
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn the_automatic_check_asks_once_and_a_scan_says_why_nothing_was_fixed() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-autoask2504-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let folder = music.join("Fakes");
    let song = fake_song(&folder, 1, "Made");
    let before = std::fs::read(&song).unwrap();

    // ---- "As detected" leaves the song at 24 bits: the automatic check says nothing, a scan
    // started by hand says which setting it is
    let mut cfg = settings(&music);
    cfg.fix_after_scan = "Fix them automatically".into();
    cfg.fix_bits = "As detected".into();
    cfg.show_summary_popup = false;
    let (ctx, mut p) = start(&cfg);
    run_until(&ctx, &mut p, "the check", |p| checked(p, 1));
    assert!(!p.scanner.status.contains("Target bit depth"), "{}", p.scanner.status);
    p.check_library();
    run_until(&ctx, &mut p, "the scan", |p| checked(p, 1));
    assert_eq!(p.page, Page::Quality);
    let why = "1 file(s) are not changed: 1 made from MP3/AAC and left at 24-bit, because Target bit depth is 'As detected'";
    assert!(p.scanner.status.contains(why), "{}", p.scanner.status);
    p.on_exit();
    drop(p);

    // ---- the app was closed while a song was being fixed: it stays as it was, with nothing left
    // beside it
    let fake = analyze_file(&song, None, false, false, Some(&cfg));
    cfg.fix_bits = "16-bit for CD-sourced files".into();
    let gate = FixGate::default();
    gate.close(Duration::ZERO);
    let outcome = run_fix_in(&plan_fix(&fake, &cfg).unwrap(), &cfg, &gate);
    assert!(!outcome.ok && outcome.message.contains("the app was closed"), "{}", outcome.message);
    assert_eq!(std::fs::read(&song).unwrap(), before);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);

    // ---- originals would be deleted: the user is asked first, once for the song as it is
    cfg.fix_backup = "Delete it (no backup)".into();
    let (ctx, mut p) = start(&cfg);
    run_until(&ctx, &mut p, "the question", |p| p.scanner.confirm.is_some());
    assert_eq!(p.scanner.confirm.as_ref().unwrap().title, "Delete originals?");
    assert!(p.scanner.fix_win.as_ref().is_some_and(|w| !w.hidden && !w.is_running()));
    assert_eq!(std::fs::read(&song).unwrap(), before);
    (p.scanner.confirm, p.scanner.fix_win) = (None, None); // No, and Close
    p.on_exit();
    drop(p);
    let (ctx, mut p) = start(&cfg);
    run_until(&ctx, &mut p, "the check after No", |p| checked(p, 1));
    assert!(p.scanner.confirm.is_none() && p.scanner.fix_win.is_none());

    // ---- "Ask whether to fix them": a new song is asked about, the one answered already is not
    p.scanner.cfg.fix_after_scan = "Ask whether to fix them".into();
    fake_song(&folder, 2, "New");
    p.update_library();
    run_until(&ctx, &mut p, "the question about the new song", |p| p.scanner.confirm.is_some());
    let text = p.scanner.confirm.as_ref().unwrap().text.clone();
    assert!(text.starts_with("1 fake file(s) can be fixed to the resolution they really have. Fix them now?"), "{text}");
    p.scanner.confirm = None;
    assert_eq!(std::fs::read(&song).unwrap(), before);
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
