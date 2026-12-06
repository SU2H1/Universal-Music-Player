//! 2.6 item 1ao in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: the Quality Check page's Details text has its own
//! scroll bar when it is longer than its space, the badge, facts and buttons above it stay
//! put, and every line of it can be scrolled into view.

use egui::{pos2, vec2, Event, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// The test's own files (results, settings, library, player state, themes…) in `tmp`.
fn isolate(tmp: &std::path::Path) {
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
}

/// A fake hi-res song (pink noise at 44.1 kHz, upsampled to 96 kHz / 24 bits): its details
/// have reasons, Fix's advice, the measurements and the path, more than the space holds.
fn fake_song(dir: &std::path::Path) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join("01 Upsampled.flac").to_string_lossy().into_owned();
    let args = [
        "-v", "error", "-y", "-f", "lavfi", "-i", "anoisesrc=d=12:c=pink:r=44100:a=0.3", "-ar", "96000", "-sample_fmt", "s32",
        "-metadata", "title=Upsampled", "-metadata", "artist=Example", "-metadata", "album=Fakes", &out,
    ];
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// What one frame drew: every text with where it was and the rectangle it was clipped to,
/// and every filled rectangle with its clip.
type Drawn = (Vec<(String, Rect, Rect)>, Vec<(Rect, Rect)>);

/// One frame of the 1024 x 768 window with these events, and what it drew.
fn frame(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Drawn {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Drawn) {
        match shape {
            egui::Shape::Text(t) => out.0.push((t.galley.text().to_string(), t.visual_bounding_rect(), clip)),
            egui::Shape::Rect(r) => out.1.push((r.rect, clip)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = (vec![], vec![]);
    out.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut v));
    out.drop_without_applying_deltas();
    v
}

/// One frame: the texts drawn.
fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect, Rect)> {
    frame(ctx, p, events).0
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect, Rect)> {
    for _ in 0..5 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn find<'a>(texts: &'a [(String, Rect, Rect)], s: &str) -> Option<&'a (String, Rect, Rect)> {
    texts.iter().find(|(t, _, _)| t == s)
}

fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)]);
}

/// A wheel scroll of `dy` points over `at`, then frames until it has settled.
fn wheel(ctx: &egui::Context, p: &mut Player, at: egui::Pos2, dy: f32) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    let ev = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, dy),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Default::default(),
    };
    run(ctx, p, vec![ev]);
    for _ in 0..40 {
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn quality_check_details_scroll_on_their_own_at_1024_by_768() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    let tmp = std::env::temp_dir().join(format!("rhr-qcdetails26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let path = fake_song(&music.join("Fakes"));
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == 1 && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    p.check_library();
    assert_eq!(p.page, Page::Quality);
    let t0 = Instant::now();
    while p.scanner.scanning || !p.scanner.results.contains_key(&path) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for the scan");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    p.scanner.info = None; // (the scan's summary)
    let texts = settle(&ctx, &mut p);
    let row = find(&texts, "01 Upsampled.flac").expect("the file's row").1;
    click(&ctx, &mut p, row.center());
    let texts = settle(&ctx, &mut p);

    // the Details have room for three lines at least, inside the window, under the buttons
    let room = p.scanner.details_rect.expect("the Details");
    let details = texts.iter().find(|(t, _, _)| t.starts_with("• ")).cloned().expect("the Details text");
    let buttons = find(&texts, "Open Folder").expect("the buttons").1;
    // (the verdict is also a filter above the list and the row's first column; the badge is lowest)
    let badge = texts.iter().filter(|(t, _, _)| t == "Fake hi-res").map(|x| x.1).max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    assert!(room.height() >= 45.0, "room for three lines: {room:?}");
    assert!(room.top() > buttons.bottom() && details.2.bottom() <= H - 30.0, "{room:?} {details:?}");
    assert!((details.2.bottom() - room.bottom()).abs() < 2.0, "the Details are cut only at the room's own edge: {details:?} {room:?}");
    assert!(details.1.height() > room.height() + 40.0, "longer than its room: {details:?} {room:?}");
    // (the file list above keeps its row)
    let listed = texts.iter().filter(|(t, _, _)| t == "01 Upsampled.flac").find(|x| x.1.top() < badge.top() - 30.0).cloned().expect("the row");
    assert!(listed.2.contains_rect(listed.1), "the file's row is still whole: {listed:?}");
    // its own scroll bar, at its right
    let drawn = frame(&ctx, &mut p, vec![]);
    let bar = |d: &Drawn| d.1.iter().filter(|(r, _)| r.left() >= room.right() - 1.0 && r.right() <= room.right() + 20.0 && r.top() >= room.top() - 1.0 && r.bottom() <= room.bottom() + 1.0 && r.height() < room.height() - 2.0).map(|x| x.0).next();
    let handle = bar(&drawn).expect("a scroll bar beside the Details");

    // scrolled to the end: the last line (the path) comes into view; the rest stays put
    wheel(&ctx, &mut p, room.center(), -2000.0);
    let drawn = frame(&ctx, &mut p, vec![]);
    let after = drawn.0.iter().find(|(t, _, _)| t.starts_with("• ")).cloned().expect("the Details text");
    assert!(after.1.top() < details.1.top() - 40.0, "scrolled: {after:?}");
    assert!(after.1.bottom() <= after.2.bottom() + 1.0, "the last line is reachable: {after:?}");
    assert!(after.0.trim_end().ends_with(path.as_str()), "{:?}", after.0);
    assert_eq!(find(&drawn.0, "Open Folder").map(|x| x.1), Some(buttons), "the buttons stay put");
    assert!(drawn.0.iter().any(|(t, r, _)| t == "Fake hi-res" && *r == badge), "the badge stays put");
    assert_eq!(p.scanner.details_rect, Some(room));
    let moved = bar(&drawn).expect("the scroll bar");
    assert!(moved.top() > handle.top() + 10.0, "the handle moved down: {handle:?} {moved:?}");

    // another file's Details start at the top again
        drop(p);
    std::env::remove_var("REALHIRES_NO_ANIMATION");
    let _ = std::fs::remove_dir_all(&tmp);
}
