//! 2.12 in the egui player (the tests; Rust app only), headlessly in a 1024 x 768 window like
//! the CI runners' screens.
//!
//! * Choose Lyrics (the user's "Allow user to choose which lyric"): Choose Lyrics… on the
//!   Lyrics tab of a song's Properties opens the lyrics window listing every lyrics LRCLIB has
//!   for the song (the exact match first and marked), although the song has lyrics already;
//!   nothing is saved until one is picked, and the one picked replaces the song's lyrics.  The
//!   window's Show all results lists them again.  Fake LRCLIB on 127.0.0.1.
//! * The theme switcher (the user's "choose themes ... easily switch from one to another or
//!   go back to default or the one you were using earlier"): Settings → Appearance → Themes
//!   shows every theme as a tile (built-in, imported), a click uses it, Back to <theme> goes
//!   to the one used before (kept in player.json), Use the Default Theme to Match the system.
//! * Playing on while the window is hidden (the user's "if im tabbed out, song stops
//!   playing"): with only `App::logic()` called, as eframe does for a minimised window, the
//!   next song still starts, with and without gapless playback.

use egui::{pos2, vec2, Event, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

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

/// A fake LRCLIB: /api/get answers the studio version (id 1, synced, 3:21), /api/search the
/// live version (id 3, synced, 3:50) and the studio one again.  Every request line is kept.
fn fake_lrclib(asked: Arc<Mutex<Vec<String>>>) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        const STUDIO: &str = r#"{"id": 1, "trackName": "Rain Song", "artistName": "The Band", "albumName": "Weather", "duration": 201.0, "instrumental": false, "plainLyrics": "Rain falls", "syncedLyrics": "[00:01.00] Rain falls"}"#;
        const LIVE: &str = r#"{"id": 3, "trackName": "Rain Song (Live)", "artistName": "The Band", "albumName": "Live", "duration": 230.0, "instrumental": false, "plainLyrics": "Live rain", "syncedLyrics": "[00:02.00] Live rain"}"#;
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut req = vec![];
            let mut buf = [0u8; 1024];
            while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => req.extend_from_slice(&buf[..n]),
                }
            }
            let line = String::from_utf8_lossy(&req).lines().next().unwrap_or("").to_string();
            asked.lock().unwrap().push(line.clone());
            let body = if line.starts_with("GET /api/search?") { format!("[{LIVE}, {STUDIO}]") } else { STUDIO.to_string() };
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

/// One frame of the 1024 x 768 window with these events: every text drawn and where.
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

fn names(texts: &[(String, Rect)]) -> Vec<&str> {
    texts.iter().map(|(t, _)| t.as_str()).collect()
}

fn read(path: &str) -> String {
    std::fs::read_to_string(realhires::lyrics::sidecar(path, ".lrc")).unwrap_or_default()
}

#[test]
fn choose_lyrics_212_from_properties_and_the_lyrics_window() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-choose212-{}", std::process::id()));
    isolate(&tmp);
    std::env::set_var(realhires::lyrics::INTERVAL_ENV, "0");
    let dir = tmp.join("Music").join("Weather");
    std::fs::create_dir_all(&dir).unwrap();
    let path = realhires::paths::abspath(&dir.join("01 Rain Song.flac").to_string_lossy());
    let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=8000:duration=201", "-metadata", "title=Rain Song", "-metadata", "artist=The Band", "-metadata", "album=Weather", &path];
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    // the lyrics it has already (found before, or written by another program)
    std::fs::write(realhires::lyrics::sidecar(&path, ".lrc"), "[00:01.00] First words\n").unwrap();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    cfg.lyrics_server = fake_lrclib(asked.clone());
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.library_updating());

    // ---- Properties → Lyrics: Choose Lyrics… beside Get lyrics…
    settle(&ctx, &mut p);
    p.edit_song_info(&path);
    p.edit_info.as_mut().expect("Properties").tab = crate::editinfo::PropTab::Lyrics;
    let t0 = Instant::now();
    let mut last = None;
    let button = loop {
        assert!(t0.elapsed() < Duration::from_secs(30), "no Choose Lyrics… on the Lyrics tab");
        run(&ctx, &mut p, vec![]);
        let at = p.prop_view.as_ref().filter(|v| v.lyrics.is_some()).and_then(|v| v.buttons.iter().find(|(t, _)| *t == "Choose Lyrics…").map(|(_, r)| *r));
        if at.is_some() && at == last {
            break at.unwrap();
        }
        last = at;
    };
    assert!(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H)).contains_rect(button), "{button:?}");
    click(&ctx, &mut p, button.center());
    p.edit_info = None;
    p.prop_view = None;
    run_until(&ctx, &mut p, "LRCLIB's lyrics for the song", |p| {
        p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running && w.candidates.get(&path).is_some_and(|c| c.len() == 2))
    });
    let lines = asked.lock().unwrap().clone();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("GET /api/get?track_name=Rain+Song&artist_name=The+Band&album_name=Weather&duration=201 "), "{lines:?}");
    assert!(lines[1].starts_with("GET /api/search?track_name=Rain+Song&artist_name=The+Band "), "{lines:?}");
    assert_eq!(read(&path), "[00:01.00] First words\n", "nothing saved before a pick, though one matches exactly");
    let w = p.scanner.lyrics_win.as_ref().unwrap();
    assert!(w.choosing.contains(&path));
    let texts = settle(&ctx, &mut p);
    let has = |t: &str| texts.iter().any(|(s, _)| s == t);
    for t in [
        "All of LRCLIB's lyrics for these names; the ones you pick replace the song's lyrics:",
        "Pick the lyrics to use",
        "Pick the lyrics to use from LRCLIB's results below.",
        "Show all results",
    ] {
        assert!(has(t), "{t:?} is shown: {:?}", names(&texts));
    }
    let exact = texts.iter().find(|(s, _)| s == "Rain Song — The Band  ·  Weather  ·  3:21  ·  Synced lyrics  ·  Exact match").map(|(_, r)| *r);
    let live = texts.iter().find(|(s, _)| s == "Rain Song (Live) — The Band  ·  Live  ·  3:50  ·  Synced lyrics").map(|(_, r)| *r);
    let (exact, live) = (exact.expect("the exact match, marked"), live.expect("the live version"));
    assert!(exact.top() < live.top(), "the exact match first");
    let w = p.scanner.lyrics_win.as_ref().unwrap();
    let win = ctx.memory(|m| m.area_rect(egui::Id::unique("lyrics-window"))).expect("the window");
    assert!(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H)).contains_rect(win), "the window fits 1024 x 768: {win:?}");
    assert!(w.picks.len() == 2 && w.picks.iter().all(|r| win.contains_rect(*r)), "{:?}", w.picks);

    // ---- 2.36: the live version's lyrics read before picking it, then hidden again
    assert_eq!(w.previews.len(), 2, "a Show lyrics button for each result");
    assert!(!texts.iter().any(|(s, _)| s.contains("Live rain")), "no lyrics shown before asked");
    let show_live = w.previews[1];
    click(&ctx, &mut p, show_live.center());
    let texts = settle(&ctx, &mut p);
    assert!(texts.iter().any(|(s, _)| s.contains("00:02.00") && s.contains("Live rain")), "the live lyrics with their timing: {:?}", names(&texts));
    assert!(!texts.iter().any(|(s, _)| s.contains("Rain falls")), "only the result asked for");
    assert!(texts.iter().any(|(s, _)| s == "Hide lyrics"));
    assert_eq!(p.scanner.lyrics_win.as_ref().unwrap().preview.get(&path), Some(&1));
    assert!(read(&path).contains("First words"), "showing lyrics saves nothing");
    let hide = p.scanner.lyrics_win.as_ref().unwrap().previews[1];
    click(&ctx, &mut p, hide.center());
    let texts = settle(&ctx, &mut p);
    assert!(!texts.iter().any(|(s, _)| s.contains("Live rain")), "hidden again");
    let pick_live = p.scanner.lyrics_win.as_ref().unwrap().picks[1];

    // ---- the live version picked: it replaces the song's lyrics
    let gen = p.scanner.lyrics_gen;
    click(&ctx, &mut p, pick_live.center());
    assert!(read(&path).contains("Live rain"), "the picked lyrics replace the song's: {:?}", read(&path));
    assert!(p.scanner.lyrics_gen > gen, "the app shows them");
    let w = p.scanner.lyrics_win.as_ref().unwrap();
    assert!(!w.choosing.contains(&path));

    // ---- Show all results lists them again; the studio version picked back
    settle(&ctx, &mut p);
    let show_all = p.scanner.lyrics_win.as_ref().unwrap().show_all.expect("Show all results");
    asked.lock().unwrap().clear();
    click(&ctx, &mut p, show_all.center());
    run_until(&ctx, &mut p, "the list again", |p| {
        p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running && w.choosing.contains(&path) && w.candidates.get(&path).is_some_and(|c| c.len() == 2))
    });
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert!(read(&path).contains("Live rain"), "still nothing saved before a pick");
    settle(&ctx, &mut p);
    // ---- 2.49.1: lyrics that squeeze a verse into a few seconds are marked
    let squeezed: String = (0..12).map(|i| format!("[02:0{}.{}0]Line {i} of a verse with quite a few words\n", i / 3, i % 3 * 3)).collect();
    let bad = realhires::lyrics::Lyrics { synced: squeezed, title: "Rain Song".into(), artist: "The Band".into(), how: "search".into(), ..Default::default() };
    p.scanner.lyrics_win.as_mut().unwrap().candidates.get_mut(&path).unwrap().push(bad);
    let texts = settle(&ctx, &mut p);
    assert!(names(&texts).contains(&"Wrong times from 2:00 on  ·  Rain Song — The Band  ·  Synced lyrics"), "{:?}", names(&texts));
    assert_eq!(names(&texts).iter().filter(|t| t.starts_with("Wrong times")).count(), 1, "only that one");
    p.scanner.lyrics_win.as_mut().unwrap().candidates.get_mut(&path).unwrap().pop();
    settle(&ctx, &mut p);
    let pick_exact = p.scanner.lyrics_win.as_ref().unwrap().picks[0];
    click(&ctx, &mut p, pick_exact.center());
    assert!(read(&path).contains("Rain falls"), "{:?}", read(&path));

    // ---- in Japanese
    i18n::set_thread_language("日本語");
    assert_eq!(i18n::tr("Choose Lyrics…"), "歌詞を選ぶ…");
    assert_eq!(i18n::tr("Show lyrics"), "歌詞を表示");
    i18n::set_thread_language("English");
    drop(p);
    std::env::remove_var(realhires::lyrics::INTERVAL_ENV);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The tile of the theme `name` on the Settings page, scrolled into view.
fn tile(ctx: &egui::Context, p: &mut Player, name: &str) -> Rect {
    let view = Rect::from_min_max(pos2(0.0, 90.0), pos2(W, H - 90.0));
    for _ in 0..60 {
        settle(ctx, p);
        let r = p.theme_tiles.iter().find(|(n, _)| n == name).map(|(_, r)| *r).unwrap_or_else(|| panic!("no tile for {name}: {:?}", p.theme_tiles));
        if view.contains_rect(r) {
            return r;
        }
        let dy = if r.bottom() > view.bottom() { -120.0 } else { 120.0 };
        let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: egui::TouchPhase::Move, modifiers: Default::default(), source: egui::MouseWheelSource::Unknown };
        run(ctx, p, vec![Event::PointerMoved(pos2(W * 0.6, H / 2.0))]);
        run(ctx, p, vec![wheel]);
    }
    panic!("the tile of {name} could not be scrolled into view");
}

fn theme_button(p: &Player, which: &str) -> Option<Rect> {
    p.theme_buttons.iter().find(|(w, _)| *w == which).map(|(_, r)| *r)
}

/// Use the Default Theme or Back to <theme>, scrolled into view (2.28: a theme may bring a
/// layout with the playback bar at the bottom, over the foot of the page).
fn button(ctx: &egui::Context, p: &mut Player, which: &str) -> Rect {
    let view = Rect::from_min_max(pos2(0.0, 90.0), pos2(W, H - 90.0));
    for _ in 0..60 {
        settle(ctx, p);
        let r = theme_button(p, which).unwrap_or_else(|| panic!("no {which} button"));
        if view.contains_rect(r) {
            return r;
        }
        let dy = if r.bottom() > view.bottom() { -120.0 } else { 120.0 };
        let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: egui::TouchPhase::Move, modifiers: Default::default(), source: egui::MouseWheelSource::Unknown };
        run(ctx, p, vec![Event::PointerMoved(pos2(W * 0.6, H / 2.0))]);
        run(ctx, p, vec![wheel]);
    }
    panic!("the {which} button could not be scrolled into view");
}

#[test]
fn theme_switcher_212_tiles_previous_and_default() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-themes212-{}", std::process::id()));
    isolate(&tmp);
    let mut cfg = Settings::default();
    cfg.theme = "Light".into();
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run(&ctx, &mut p, vec![]);
    p.go(Page::Settings);
    let t = settle(&ctx, &mut p);
    let appearance = t.iter().find(|(s, _)| s == "Appearance").map(|(_, r)| *r).expect("Appearance");
    click(&ctx, &mut p, appearance.center());
    settle(&ctx, &mut p);
    // every theme: Match the system, the eleven built-in ones (the three of 2.11 included)
    let shown: Vec<String> = p.theme_tiles.iter().map(|(n, _)| n.clone()).collect();
    assert_eq!(shown, realhires::themes::names(&[]), "{shown:?}");
    for name in ["Mainstream", "Ethical", "Skin Head"] {
        assert!(shown.iter().any(|n| n == name), "{name} comes with the app");
    }
    assert!(p.previous_theme().is_none(), "no theme before the first");
    assert!(theme_button(&p, "previous").is_none());

    // ---- a click uses the theme at once; Back to Light goes back
    let r = tile(&ctx, &mut p, "Ethical");
    click(&ctx, &mut p, r.center());
    assert_eq!(p.scanner.cfg.theme, "Ethical");
    settle(&ctx, &mut p);
    assert_eq!(p.state.previous_theme, "Light");
    assert_eq!(realhires::settings::load(None).theme, "Ethical", "saved");
    let texts = settle(&ctx, &mut p);
    assert!(texts.iter().any(|(s, _)| s == "Back to Light"), "{:?}", names(&texts));
    let r = tile(&ctx, &mut p, "Skin Head");
    click(&ctx, &mut p, r.center());
    assert_eq!(p.scanner.cfg.theme, "Skin Head");
    settle(&ctx, &mut p);
    assert_eq!(p.state.previous_theme, "Ethical");
    let back = button(&ctx, &mut p, "previous");
    click(&ctx, &mut p, back.center());
    assert_eq!(p.scanner.cfg.theme, "Ethical", "the theme used before");
    settle(&ctx, &mut p);
    assert_eq!(p.state.previous_theme, "Skin Head", "and back again");

    // ---- an imported theme gets its tile, and switching to and from it works the same
    let mine = realhires::themes::Theme { name: "My Night".into(), ..realhires::themes::builtin("Dark").unwrap() };
    let file = tmp.join("My Night.json");
    std::fs::write(&file, realhires::themes::export_theme(&mine)).unwrap();
    p.import_theme_path(&file);
    assert_eq!(p.scanner.cfg.theme, "My Night");
    settle(&ctx, &mut p);
    assert_eq!(p.state.previous_theme, "Ethical");
    assert!(p.theme_tiles.iter().any(|(n, _)| n == "My Night"), "{:?}", p.theme_tiles);
    let r = tile(&ctx, &mut p, "Light");
    click(&ctx, &mut p, r.center());
    settle(&ctx, &mut p);
    let back = button(&ctx, &mut p, "previous");
    click(&ctx, &mut p, back.center());
    assert_eq!(p.scanner.cfg.theme, "My Night");

    // ---- Use the Default Theme: Match the system; the previous theme is kept in player.json
    settle(&ctx, &mut p);
    let default = button(&ctx, &mut p, "default");
    click(&ctx, &mut p, default.center());
    assert_eq!(p.scanner.cfg.theme, realhires::themes::SYSTEM);
    settle(&ctx, &mut p);
    assert_eq!(p.state.previous_theme, "My Night");
    assert_eq!(playerstate::load(None).previous_theme, "My Night", "saved");
    let texts = settle(&ctx, &mut p);
    assert!(texts.iter().any(|(s, _)| s == "Back to My Night"), "{:?}", names(&texts));

    // ---- in Japanese
    i18n::set_thread_language("日本語");
    assert_eq!(i18n::tr("Use the Default Theme"), "デフォルトのテーマに戻す");
    i18n::set_thread_language("English");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The user's report of 2026-12-09 (2.13), "the layout of optional themes is clipping with the
/// scroll bar on the right": egui's scroll bar floats over the page's right edge and takes no
/// room, so a row's last tile ran under it.  At every window width the tiles keep clear of the
/// bar at its widest (hovered), outline included.
#[test]
fn theme_tiles_keep_clear_of_the_scroll_bar_213() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-themebar213-{}", std::process::id()));
    isolate(&tmp);
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run(&ctx, &mut p, vec![]);
    p.go(Page::Settings);
    let t = settle(&ctx, &mut p);
    let appearance = t.iter().find(|(s, _)| s == "Appearance").map(|(_, r)| *r).expect("Appearance");
    click(&ctx, &mut p, appearance.center());
    settle(&ctx, &mut p);
    assert!(!p.theme_tiles.is_empty());
    let frame_at = |p: &mut Player, w: f32| {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, H))), ..Default::default() };
        ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
    };
    let scroll = ctx.global_style().spacing.scroll;
    let bar = scroll.bar_width + scroll.bar_outer_margin;
    let outline = 3.0; // the theme in use
    let mut widths = 0;
    for w in (1024..=1200).step_by(3) {
        for _ in 0..3 {
            frame_at(&mut p, w as f32);
        }
        let view = p.settings_view;
        assert!(view.width() > 200.0, "{w}: {view:?}");
        for (name, r) in &p.theme_tiles {
            assert!(r.right() + outline <= view.right() - bar, "{w} px: {name} {r:?} under the scroll bar of {view:?}");
        }
        widths += 1;
    }
    assert!(widths > 50);
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// One `App::logic()` call as eframe makes it while the window is minimised: no ui pass, only
/// the window's state in the input.
fn hidden_logic(ctx: &egui::Context, p: &mut Player) {
    let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), ..Default::default() };
    let info = egui::ViewportInfo { minimized: Some(true), occluded: Some(false), focused: Some(false), ..Default::default() };
    raw.viewports.insert(egui::ViewportId::ROOT, info);
    let _ = ctx.run_logic(&raw, |ctx| p.logic(ctx));
}

/// The user's report of 2026-12-09, "if im tabbed out, song stops playing": eframe calls only
/// `App::logic()` while the window is hidden, so the songs must go on from there: the next
/// song starts when one ends (with and without gapless playback), and a shown window is left
/// to `ui()`.
#[test]
fn songs_go_on_while_the_window_is_hidden_212() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-hidden212-{}", std::process::id()));
    isolate(&tmp);
    let dir = tmp.join("Music").join("Short");
    std::fs::create_dir_all(&dir).unwrap();
    let mut songs = vec![];
    for (n, title) in ["One", "Two", "Three", "Four"].iter().enumerate() {
        let path = realhires::paths::abspath(&dir.join(format!("0{} {title}.flac", n + 1)).to_string_lossy());
        let src = format!("sine=frequency={}:sample_rate=8000:duration=1.5", 300 + 50 * n);
        let meta = [format!("title={title}"), "artist=Quick".into(), "album=Short".into(), format!("track={}", n + 1)];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&path);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
        songs.push(path);
    }
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == songs.len() && !p.library_updating());
    let playing = |p: &Player| p.now.as_ref().filter(|n| n.active).map(|n| n.path.clone());
    let wait_hidden = |ctx: &egui::Context, p: &mut Player, want: &str| {
        let t0 = Instant::now();
        while playing(p).as_deref() != Some(want) {
            assert!(t0.elapsed() < Duration::from_secs(30), "{want} never started while hidden; playing {:?}", playing(p));
            hidden_logic(ctx, p);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    // gapless (the default): from the first song to the last, the window hidden all along
    p.play_list(songs.clone(), Some(&songs[0]), "Short");
    run(&ctx, &mut p, vec![]);
    for want in &songs[1..] {
        wait_hidden(&ctx, &mut p, want);
    }
    let t0 = Instant::now();
    while p.is_playing() {
        assert!(t0.elapsed() < Duration::from_secs(30), "the last song never ended while hidden");
        hidden_logic(&ctx, &mut p);
        std::thread::sleep(Duration::from_millis(20));
    }
    // without gapless playback the next song is started by the player itself
    p.scanner.cfg.gapless = false;
    p.engine.set_gapless(false);
    p.play_list(songs.clone(), Some(&songs[0]), "Short");
    run(&ctx, &mut p, vec![]);
    wait_hidden(&ctx, &mut p, &songs[1]);
    wait_hidden(&ctx, &mut p, &songs[2]);
    // a shown window: logic() leaves everything to ui()
    let shown = egui::RawInput {
        viewports: std::iter::once((egui::ViewportId::ROOT, egui::ViewportInfo { minimized: Some(false), occluded: Some(false), ..Default::default() })).collect(),
        ..Default::default()
    };
    let before = playing(&p);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(3) {
        let _ = ctx.run_logic(&shown, |ctx| p.logic(ctx));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(playing(&p), before, "nothing done by logic() for a shown window");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
