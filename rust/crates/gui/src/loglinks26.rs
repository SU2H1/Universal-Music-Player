//! 2.6 item 12 (the part left after 1z; Rust app only): a song that failed in Download synced
//! lyrics has **Show in Log** under its details, which opens the log window at that failure's
//! entry (the newest "lyrics" entry written before the window heard of the failure), and the
//! Fix window's failed rows and its pop-up ask the same for "fix" (`App::log_request`, taken by
//! `Player::windows()`, `Player::show_log_before()`).  Headless, 1024 x 768.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::applog;
use realhires::lyrics::{LyricsOutcome, Status};
use realhires::settings::Settings;
use realhires::{musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::Player;

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    v
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(1019.0, 763.0))]);
}

fn test(ja: bool) {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language(if ja { "ja" } else { "en" });
    let tmp = std::env::temp_dir().join(format!("rhr-loglinks26-{}-{}", ja, std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let logs = tmp.join("logs");
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(applog::LOGS_ENV, &logs);
    applog::use_folder(None);

    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let song = music.join("Broken Lookup.flac").to_string_lossy().into_owned();
    let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=8000:duration=2", "-metadata", "title=Broken Lookup", "-metadata", "artist=Some Band", &song];
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    let song = realhires::paths::abspath(&song);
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

    // ---- the lyrics window: an earlier failure, then this song's, as LRCLIB's client logs them
    applog::error("lyrics", "an earlier song: LRCLIB could not be reached");
    std::thread::sleep(Duration::from_millis(20));
    applog::error("lyrics", &format!("{song}: LRCLIB answered HTTP 500"));
    let written = applog::read_entries(&logs, 1000, |_| true);
    let entry = written.iter().rev().find(|e| e.source == "lyrics").unwrap().time.clone();
    std::thread::sleep(Duration::from_millis(20));
    for i in 0..60 {
        applog::info("app", &format!("a later entry {i}")); // not the newest entry of the log
    }
    p.scanner.download_lyrics(vec![song.clone()]);
    let w = p.scanner.lyrics_win.as_mut().expect("the lyrics window");
    w.done(LyricsOutcome::new(&song, Status::Failed, "LRCLIB answered HTTP 500.".into()));
    let t = settle(&ctx, &mut p);
    assert!(p.scanner.lyrics_win.as_ref().unwrap().log_link.is_none(), "only under a chosen failed song");
    let row = t.iter().find(|(s, _)| s == "Broken Lookup.flac").expect("the song's row").1;
    click(&ctx, &mut p, row.center());
    settle(&ctx, &mut p);
    let link = p.scanner.lyrics_win.as_ref().unwrap().log_link.expect("Show in Log under the failed song");
    let t = settle(&ctx, &mut p);
    let label = if ja { "ログで表示" } else { "Show in Log" };
    assert!(t.iter().any(|(s, r)| s == label && r.intersects(link)), "{label} is drawn there");
    click(&ctx, &mut p, link.center());
    let w = p.log_win.as_ref().expect("the log window is open");
    assert_eq!(w.mark, Some((entry.clone(), "lyrics".to_string())), "at this song's entry, not the newest");
    let m = w.marked.expect("the entry is among those shown");
    assert!(w.shown()[m].message.ends_with("LRCLIB answered HTTP 500"), "{:?}", w.shown()[m]);
    p.log_win = None;
    p.scanner.lyrics_win = None;

    // ---- the Fix window and its pop-up ask for "fix" the same way
    applog::error("fix", &format!("{song}: FFmpeg could not convert it"));
    let fixed = applog::read_entries(&logs, 1000, |_| true).iter().rev().find(|e| e.source == "fix").unwrap().time.clone();
    std::thread::sleep(Duration::from_millis(20));
    p.scanner.log_request = Some((applog::stamp(&chrono::Local::now().naive_local()), "fix"));
    run(&ctx, &mut p, vec![]);
    assert!(p.scanner.log_request.is_none(), "taken");
    assert_eq!(p.log_win.as_ref().and_then(|w| w.mark.clone()), Some((fixed, "fix".to_string())));
    p.log_win = None;

    // ---- nothing logged for it: the log opens at its end
    p.scanner.log_request = Some(("2000-01-01 00:00:00.000".into(), "fix"));
    run(&ctx, &mut p, vec![]);
    assert!(p.log_win.is_some(), "the log opens anyway");

    realhires::i18n::set_thread_language("en");
    applog::stop();
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn log_links_26_lyrics_and_fix_failures_open_their_entries() {
    test(false);
}

#[test]
fn log_links_26_in_japanese() {
    test(true);
}
