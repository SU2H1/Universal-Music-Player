//! 2.6 item 1al in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens, with a fake LRCLIB on 127.0.0.1.
//!
//! A song without lyrics opens with 1v's centred cover (also after a song that showed its
//! lyrics), without Get lyrics while the lyrics half is closed (2.11.1); the Lyrics button opens the halves with Get lyrics in the centre of the lyrics
//! half, which says "Looking for lyrics…" while LRCLIB is asked, gives way to the lyrics
//! found, or says that LRCLIB has none and stays for another try; pressed again, the half
//! closes.  An instrumental song keeps its centred cover.

use egui::{pos2, vec2, Event, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::player::{NpMode, NpTab, Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

fn song(dir: &std::path::Path, n: usize, title: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{:02} {title}.flac", n)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=60", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Aurora Fields".to_string(), "album=Northern Lights".to_string(), format!("track={n}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// A fake LRCLIB: "Midnight Sun" has synced lyrics, given only once `gate` is open (so the
/// test sees the lookup running); every other song has none.
fn fake_lrclib(gate: Arc<AtomicBool>) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let gate = gate.clone();
            std::thread::spawn(move || {
                let mut req = vec![];
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&req).lines().next().unwrap_or("").to_string();
                let (status, body) = if line.starts_with("GET /api/get?") && line.contains("track_name=Midnight") {
                    let t0 = Instant::now();
                    while !gate.load(Ordering::SeqCst) && t0.elapsed() < Duration::from_secs(60) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    (
                        "200 OK",
                        r#"{"id": 7, "trackName": "Midnight Sun", "artistName": "Aurora Fields", "albumName": "Northern Lights", "duration": 60.0, "instrumental": false, "plainLyrics": "Midnight sun\nOver the bay", "syncedLyrics": "[00:00.50] Midnight sun\n[00:03.00] Over the bay"}"#,
                    )
                } else if line.starts_with("GET /api/search?") {
                    ("200 OK", "[]")
                } else {
                    ("404 Not Found", r#"{"message": "Failed to find specified track"}"#)
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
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

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&mut Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
}

fn at(texts: &[(String, Rect)], s: &str) -> Option<Rect> {
    texts.iter().find(|(t, _)| t == s).map(|(_, r)| *r)
}

/// `path` of the album playing, paused, on Now Playing.
fn play(ctx: &egui::Context, p: &mut Player, album: &[String], path: &str) {
    if p.now.as_ref().is_none_or(|n| n.path != path) {
        p.play_list(album.to_vec(), Some(path), "Northern Lights");
        run_until(ctx, p, "the song", |p| p.now.as_ref().is_some_and(|n| n.path == path));
    }
    if p.is_playing() {
        p.toggle_play();
    }
    p.go(Page::NowPlaying);
    settle(ctx, p);
}

#[test]
fn a_song_without_lyrics_opens_its_lyrics_half_with_get_lyrics_by_the_rule_of_1al() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    let tmp = std::env::temp_dir().join(format!("rhr-nolyrics26-{}", std::process::id()));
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
    std::env::set_var(realhires::lyrics::INTERVAL_ENV, "0");
    let dir = tmp.join("Music").join("Northern Lights");
    let words = song(&dir, 1, "With Words");
    let sun = song(&dir, 2, "Midnight Sun");
    let quiet = song(&dir, 3, "Quiet Field");
    let calm = song(&dir, 4, "Calm Water");
    std::fs::write(realhires::lyrics::sidecar(&words, ".lrc"), "[00:00.50] Words of the song\n[00:03.00] More words\n").unwrap();
    std::fs::write(realhires::lyrics::sidecar(&calm, ".lrc"), format!("{}\n", realhires::lyrics::INSTRUMENTAL_LRC)).unwrap();
    let gate = Arc::new(AtomicBool::new(false));
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.lyrics_server = fake_lrclib(gate.clone());
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 4 && !p.library_updating());
    let album = vec![words.clone(), sun.clone(), quiet.clone(), calm.clone()];
    play(&ctx, &mut p, &album, &words);
    assert_eq!(p.np_mode(), NpMode::Halves, "a song with lyrics shows them");
    let side = p.layout_ui.sidebar_rect.expect("the sidebar").right();
    let middle = side + (W - side) / 2.0;

    // ---- the next song has no lyrics: the centred cover, as in 1v; 2.11.1: no Get lyrics
    // under it while the lyrics half is closed (the user's report of 2026-12-09)
    play(&ctx, &mut p, &album, &sun);
    assert_eq!(p.np_mode(), NpMode::NoLyrics, "closed by default, also after a song with lyrics");
    assert_eq!(p.np_switch_value(), None, "the switch shows no lyrics");
    let cover = p.np_hits.cover.expect("the cover");
    assert!((cover.center().x - middle).abs() < 2.0, "the cover in the middle: {cover:?}");
    let texts = settle(&ctx, &mut p);
    assert!(p.np_hits.get_lyrics.is_none() && at(&texts, "Get lyrics").is_none(), "no Get lyrics with the half closed");

    // ---- the Lyrics button opens the halves: the cover on its side, Get lyrics in the centre of the lyrics half
    p.lyrics_button();
    let texts = settle(&ctx, &mut p);
    assert_eq!((p.np_mode(), p.np_switch_value()), (NpMode::Halves, Some(NpTab::Lyrics)));
    let cover = p.np_hits.cover.expect("the cover");
    assert!(cover.center().x < middle, "the cover on its side: {cover:?}");
    let get = p.np_hits.get_lyrics.expect("Get lyrics in the lyrics half");
    let half = Rect::from_min_max(pos2(middle, 0.0), pos2(W, H));
    assert!(half.contains_rect(get), "{get:?}");
    let line = at(&texts, "No lyrics for this song.").expect("the line above it");
    assert!(half.contains_rect(line) && line.bottom() <= get.top(), "{line:?} {get:?}");
    let area = p.np_hits.cover.unwrap().y_range(); // (the page's block, top to bottom, around the cover)
    assert!((get.center().y - (area.min + area.max) / 2.0).abs() < 120.0, "in the centre: {get:?} {area:?}");
    assert!(at(&texts, "Get lyrics").is_some_and(|r| get.contains_rect(r)));

    // ---- Get lyrics: "Looking for lyrics…" while LRCLIB is asked, then the lyrics take its place
    click(&ctx, &mut p, get.center());
    run_until(&ctx, &mut p, "the lookup", |p| p.scanner.lyrics_win.as_ref().is_some_and(|w| w.running));
    let texts = settle(&ctx, &mut p);
    let looking = at(&texts, "Looking for lyrics…").expect("the button while LRCLIB is asked");
    assert!(half.contains_rect(looking), "{looking:?}");
    let before = p.scanner.lyrics_win.as_ref().unwrap().outcomes.len();
    click(&ctx, &mut p, looking.center());
    assert_eq!(p.scanner.lyrics_win.as_ref().unwrap().outcomes.len(), before, "not asked twice");
    gate.store(true, Ordering::SeqCst);
    run_until(&ctx, &mut p, "the lyrics", |p| p.lyrics_of_now().is_some());
    let texts = settle(&ctx, &mut p);
    assert!(at(&texts, "Midnight sun").is_some_and(|r| half.contains_rect(r)), "the lyrics found are shown");
    assert!(at(&texts, "Looking for lyrics…").is_none() && at(&texts, "No lyrics for this song.").is_none());
    assert_eq!(p.np_mode(), NpMode::Halves);
    p.scanner.lyrics_win = None; // (the Download synced lyrics window, closed)

    // ---- the next song without lyrics starts closed again; LRCLIB has none for it
    play(&ctx, &mut p, &album, &quiet);
    assert_eq!(p.np_mode(), NpMode::NoLyrics, "closed again for the next song");
    p.lyrics_button();
    settle(&ctx, &mut p);
    assert_eq!(p.np_mode(), NpMode::Halves);
    let get = p.np_hits.get_lyrics.expect("Get lyrics");
    click(&ctx, &mut p, get.center());
    run_until(&ctx, &mut p, "LRCLIB's answer", |p| p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running && !w.outcomes.is_empty()));
    let texts = settle(&ctx, &mut p);
    let none = at(&texts, "LRCLIB has no lyrics for this song.").expect("the line says so");
    let again = at(&texts, "Get lyrics").expect("the button stays for another try");
    assert!(half.contains_rect(none) && half.contains_rect(again) && none.bottom() <= again.top(), "{none:?} {again:?}");
    // pressed again, the half closes; the cover is in the middle, with no Get lyrics under it
    // (2.11.1) and no "No lyrics found" (2.12.0: "no need to display no lyrics found")
    p.lyrics_button();
    let texts = settle(&ctx, &mut p);
    assert_eq!(p.np_mode(), NpMode::NoLyrics);
    assert!((p.np_hits.cover.unwrap().center().x - middle).abs() < 2.0);
    assert!(at(&texts, "No lyrics found").is_none() && p.np_hits.get_lyrics.is_none() && at(&texts, "Get lyrics").is_none());
    // the switch's Lyrics opens it too
    p.set_np_tab(NpTab::Lyrics);
    assert_eq!(p.np_mode(), NpMode::Halves);
    p.set_np_tab(NpTab::Lyrics);
    assert_eq!(p.np_mode(), NpMode::NoLyrics);

    // ---- an instrumental song keeps its centred cover
    p.scanner.lyrics_win = None;
    play(&ctx, &mut p, &album, &calm);
    assert_eq!(p.np_mode(), NpMode::Instrumental);
    p.lyrics_button();
    assert_eq!(p.np_mode(), NpMode::Centred, "the Lyrics button hides it as before");
    p.lyrics_button();
    assert_eq!(p.np_mode(), NpMode::Instrumental);

    drop(p);
    std::env::remove_var("REALHIRES_NO_ANIMATION");
    let _ = std::fs::remove_dir_all(&tmp);
}
