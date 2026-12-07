//! 2.6 item 1ak in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens, with a fake LRCLIB on 127.0.0.1.
//!
//! The Download synced lyrics window (opened by Get lyrics) shows the selected song's Title,
//! Artist and Album from its tags; Search again asks LRCLIB with the names typed and the
//! song's length; when they match none of its search results exactly, the results are
//! listed to pick from, and the one picked is saved next to the song.  The song's tags are
//! not changed.

use egui::{pos2, vec2, Event, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::player::Player;

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// A fake LRCLIB: /api/get knows nothing; /api/search knows "Rain Song" by The Band (synced,
/// 3:21, and plain, 4:20) when asked for "Rain", nothing else.  Every request line is kept.
fn fake_lrclib(asked: Arc<Mutex<Vec<String>>>) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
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
            let (status, body) = if line.starts_with("GET /api/search?") && line.contains("track_name=Rain&") {
                (
                    "200 OK",
                    r#"[{"id": 2, "trackName": "Rain Song", "artistName": "The Band", "albumName": "Weather", "duration": 260.0, "instrumental": false, "plainLyrics": "Plain rain", "syncedLyrics": null},
                        {"id": 1, "trackName": "Rain Song", "artistName": "The Band", "albumName": "Weather", "duration": 201.0, "instrumental": false, "plainLyrics": "Rain falls", "syncedLyrics": "[00:01.00] Rain falls"}]"#,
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

#[test]
fn download_synced_lyrics_with_other_names_by_the_rule_of_1ak() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    let tmp = std::env::temp_dir().join(format!("rhr-othernames26-{}", std::process::id()));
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
    // a song tagged in Japanese, 201 seconds long
    let dir = tmp.join("Music").join("天気");
    std::fs::create_dir_all(&dir).unwrap();
    let path = realhires::paths::abspath(&dir.join("01 雨.flac").to_string_lossy());
    let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=8000:duration=201", "-metadata", "title=雨", "-metadata", "artist=バンド", "-metadata", "album=天気", &path];
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.lyrics_server = fake_lrclib(asked.clone());
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.library_updating());

    // ---- Get lyrics: looked up by its tags, not found
    p.get_lyrics(vec![path.clone()]);
    run_until(&ctx, &mut p, "the lookup by the tags", |p| p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running && w.outcomes.len() == 1));
    assert_eq!(p.scanner.lyrics_win.as_ref().unwrap().outcomes[0].status, realhires::lyrics::Status::NotFound);
    let texts = settle(&ctx, &mut p);
    let row = at(&texts, "01 雨.flac").expect("the song's row");
    click(&ctx, &mut p, row.center());
    let texts = settle(&ctx, &mut p);
    // its names, from the tags, ready to change
    let w = p.scanner.lyrics_win.as_ref().unwrap();
    let names = w.names.get(&path).cloned().expect("the names of the selected song");
    assert_eq!((names.title.as_str(), names.artist.as_str(), names.album.as_str()), ("雨", "バンド", "天気"));
    for t in ["Search with other names", "Title", "Artist", "Album", "Search again", "雨", "バンド"] {
        assert!(at(&texts, t).is_some(), "{t:?} is shown");
    }
    let win = ctx.memory(|m| m.area_rect(egui::Id::unique("lyrics-window"))).expect("the window");
    let again = w.search_again.expect("Search again");
    assert!(win.contains_rect(again) && Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H)).contains_rect(win), "{again:?} {win:?}");

    // ---- other names: LRCLIB's results to pick from, synced first, nothing saved yet
    p.scanner.lyrics_win.as_mut().unwrap().names.insert(
        path.clone(),
        realhires::lyrics::LookupNames { title: "Rain".into(), artist: "The Band".into(), album: String::new() },
    );
    asked.lock().unwrap().clear();
    click(&ctx, &mut p, again.center());
    run_until(&ctx, &mut p, "the lookup with other names", |p| {
        p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running && w.candidates.get(&path).is_some_and(|c| c.len() == 2))
    });
    let lines = asked.lock().unwrap().clone();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("GET /api/get?track_name=Rain&artist_name=The+Band&duration=201 "), "the names typed and the song's length: {lines:?}");
    assert!(lines[1].starts_with("GET /api/search?track_name=Rain&artist_name=The+Band "), "{lines:?}");
    assert_eq!(realhires::lyrics::existing_lyrics(&path), (None, None), "nothing saved before a pick");
    let texts = settle(&ctx, &mut p);
    let first = at(&texts, "Rain Song — The Band  ·  Weather  ·  3:21  ·  Synced lyrics").expect("the synced result first");
    let second = at(&texts, "Rain Song — The Band  ·  Weather  ·  4:20  ·  Plain lyrics").expect("the plain result");
    assert!(first.top() < second.top());
    let w = p.scanner.lyrics_win.as_ref().unwrap();
    let win = ctx.memory(|m| m.area_rect(egui::Id::unique("lyrics-window"))).unwrap();
    assert!(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H)).contains_rect(win), "the window fits 1024 x 768: {win:?}");
    assert!(w.picks.len() == 2 && w.picks.iter().all(|r| win.contains_rect(*r)), "{:?}", w.picks);
    let pick = w.picks[0];

    // ---- the pick is saved next to the song; its tags stay as they were
    let gen = p.scanner.lyrics_gen;
    click(&ctx, &mut p, pick.center());
    let lrc = realhires::lyrics::sidecar(&path, ".lrc");
    assert!(std::fs::read_to_string(&lrc).is_ok_and(|t| t.contains("Rain falls")), "the picked lyrics are saved");
    assert!(p.scanner.lyrics_gen > gen, "the app shows them");
    let texts = settle(&ctx, &mut p);
    assert!(texts.iter().any(|(t, _)| t.starts_with("Synced lyrics saved")), "the row says so");
    let tags = realhires::probe::probe(&path).unwrap().tags;
    assert_eq!(realhires::probe::tag(&tags, "title"), Some("雨"), "the tags are not changed");

    // ---- 2.6.1: the song's tags edited after its quality check: once the library has read
    // it again, the check's result and Search with other names have the new names (they kept
    // the old ones for the rest of the session)
    let mut checked = realhires::verdict::FileResult::new(&path, realhires::verdict::Verdict::NotHires);
    checked.tags = tags.clone();
    checked.duration = Some(201.0);
    p.scanner.results.insert(path.clone(), checked);
    let edited = dir.join("edited.flac").to_string_lossy().into_owned();
    let args = ["-v", "error", "-y", "-i", &path, "-c", "copy", "-metadata", "title=晴れ", "-metadata", "artist=新バンド", &edited];
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    std::thread::sleep(Duration::from_millis(20)); // another modification time
    std::fs::rename(&edited, &path).unwrap();
    p.update_library();
    run_until(&ctx, &mut p, "the library read again", |p| !p.library_updating() && p.lib.tracks.first().is_some_and(|t| t.title == "晴れ"));
    let r = &p.scanner.results[&path];
    assert_eq!((realhires::probe::tag(&r.tags, "title"), realhires::probe::tag(&r.tags, "artist")), (Some("晴れ"), Some("新バンド")));
    assert_eq!(realhires::probe::tag(&r.tags, "album"), Some("天気"), "the others stay");
    settle(&ctx, &mut p);
    let names = p.scanner.lyrics_win.as_ref().unwrap().names.get(&path).cloned().expect("the names of the selected song");
    assert_eq!((names.title.as_str(), names.artist.as_str(), names.album.as_str()), ("晴れ", "新バンド", "天気"));

    drop(p);
    std::env::remove_var("REALHIRES_NO_ANIMATION");
    let _ = std::fs::remove_dir_all(&tmp);
}
