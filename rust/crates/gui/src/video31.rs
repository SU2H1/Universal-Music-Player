//! Issue #13 item 31 in the player (the test), headlessly: where the system has a web view
//! (`webview::fake::AVAILABLE`), Watch Music Video opens the Music Video window instead of the
//! browser and the song playing pauses; the window has a place for the page inside it, the page
//! hides while another window lies over it, a second song's video takes the window over, Open
//! in Browser hands the page to the browser and closes it, and Esc closes it too.  The real view is
//! tested by `tests/webview_window.rs`.

use egui::{pos2, vec2, Event, PointerButton, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::time::{Duration, Instant};

use crate::player::Player;
use crate::web::fake;

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// One frame, as `GuiApp::ui()` draws it: the texts, and where the page goes.
fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> (Vec<(String, Rect)>, Option<Rect>) {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let mut page = None;
    let out = ctx.run_ui(raw, |ui| {
        p.ui(ui);
        page = p.video_win.as_ref().and_then(|w| w.page);
        p.place_video(ui.ctx(), None);
    });
    let mut v = vec![];
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    (v, page)
}

fn settle(ctx: &egui::Context, p: &mut Player) -> (Vec<(String, Rect)>, Option<Rect>) {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn video_31_plays_inside_the_player_where_the_system_can() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-video31-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let files: Vec<String> = ["Alpha", "Bravo"]
        .iter()
        .map(|t| {
            let out = music.join(format!("{t}.flac")).to_string_lossy().into_owned();
            let title = format!("title={t}");
            let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "sine=sample_rate=8000:duration=30", "-metadata", &title, "-metadata", "artist=Band", &out];
            assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
            realhires::paths::abspath(&out)
        })
        .collect();
    let ctx = egui::Context::default();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 2 && !p.library_updating());
    p.set_video_url(&files[1], "https://www.youtube.com/watch?v=bravo").unwrap();

    // ---- without a web view (Linux): the browser, no window
    let opened = fake::opened().len();
    p.watch_music_video(&files[0]);
    assert_eq!(fake::opened().len(), opened + 1);
    assert!(p.video_win.is_none());

    // ---- with one: the window, and the song pauses
    crate::webview::fake::AVAILABLE.with(|a| a.set(true));
    p.play_list(files.clone(), Some(&files[0]), "All Songs");
    run_until(&ctx, &mut p, "the song playing", |p| p.is_playing());
    p.watch_music_video(&files[0]);
    let (t, page) = settle(&ctx, &mut p);
    assert_eq!(fake::opened().len(), opened + 1, "no browser");
    assert!(!p.is_playing(), "the song pauses");
    let shown = |t: &[(String, Rect)], s: &str| t.iter().any(|(x, _)| x == s);
    assert!(shown(&t, "Music Video") && shown(&t, "Open in Browser") && shown(&t, "Alpha — Band"), "{t:?}");
    let page = page.expect("a place for the page");
    assert!(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H)).contains_rect(page), "{page:?}");
    assert!(page.width() > 700.0 && page.height() > 400.0, "{page:?}");
    let button = t.iter().rev().find(|(x, _)| x == "Open in Browser").unwrap().1;
    assert!(button.bottom() < page.top(), "nothing of the window lies under the page");
    assert!(!p.video_win.as_ref().unwrap().covered);

    // ---- another window of the player over it: the page hides, and comes back
    p.show_log();
    settle(&ctx, &mut p);
    assert!(p.video_win.as_ref().unwrap().covered, "the log lies over the page");
    p.log_win = None;
    settle(&ctx, &mut p);
    assert!(!p.video_win.as_ref().unwrap().covered);

    // ---- another song's video takes the window over
    p.watch_music_video(&files[1]);
    let (t, _) = settle(&ctx, &mut p);
    assert!(shown(&t, "Bravo — Band"));
    assert_eq!(p.video_win.as_ref().unwrap().url, "https://www.youtube.com/watch?v=bravo");

    // ---- Open in Browser
    let at = t.iter().rev().find(|(x, _)| x == "Open in Browser").unwrap().1.center();
    run(&ctx, &mut p, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        run(&ctx, &mut p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    assert!(p.video_win.is_none());
    assert_eq!(fake::opened().last().map(String::as_str), Some("https://www.youtube.com/watch?v=bravo"));
    assert!(!p.is_playing(), "the song stays paused");

    // ---- Esc
    p.watch_music_video(&files[1]);
    settle(&ctx, &mut p);
    run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    assert!(p.video_win.is_none());

    // ---- Japanese
    i18n::set_thread_language("日本語");
    for s in ["Music Video", "Open in Browser", "The video is shown again once nothing lies over it."] {
        assert_ne!(i18n::tr(s), s);
    }
    i18n::set_thread_language("en");
    crate::webview::fake::AVAILABLE.with(|a| a.set(false));
    std::env::remove_var(realhires::trash::TRASH_ENV);
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
