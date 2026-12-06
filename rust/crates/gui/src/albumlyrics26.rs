//! 2.6 item 1r in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: Get lyrics… in an album's menu (its card's right
//! click and the album page's "…") opens Download synced lyrics for every song of the album.
//! 2.6 item 1m: Mark as Instrumental in a song's menu saves LRCGET's mark, never over lyrics.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::io::{Read, Write};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};
use realhires::tr;

const W: f32 = 1024.0;
const H: f32 = 768.0;

const TITLES: [&str; 5] = ["First", "Second", "Third", "Fourth", "Fifth"];

fn song(dir: &std::path::Path, n: usize, title: &str) -> String {
    let d = dir.join("In Order");
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=10", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Steady".into(), "album=In Order".into(), format!("track={}", n + 1), "genre=Ambient".into()];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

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

/// One frame: the texts drawn and where.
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
    let mut texts = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
    out.drop_without_applying_deltas();
    texts
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(at, true)]);
    run(ctx, p, vec![button(at, false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

/// A fake LRCLIB that knows no song (404 for everything); returns its address.
fn fake_lrclib() -> String {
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
            let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        }
    });
    url
}

/// Opens the menu with a right click (`right`) or a click at `at`, and clicks Get lyrics… in it.
fn get_lyrics_from_menu(ctx: &egui::Context, p: &mut Player, at: Pos2, right: bool) {
    let which = if right { PointerButton::Secondary } else { PointerButton::Primary };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: which, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: which, pressed: false, modifiers: Default::default() }]);
    let texts = settle(ctx, p);
    let item = texts.iter().rev().find(|(t, _)| t == "Get lyrics…").map(|(_, r)| r.center());
    let item = item.unwrap_or_else(|| panic!("no Get lyrics… in the menu: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()));
    click(ctx, p, item);
}

#[test]
fn album_lyrics_26_get_lyrics_in_the_album_menu() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-albumlyrics26-{}", std::process::id()));
    isolate(&tmp);
    std::env::set_var(realhires::lyrics::INTERVAL_ENV, "0");
    let music = tmp.join("Music");
    let mut songs: Vec<String> = TITLES.iter().enumerate().map(|(n, t)| song(&music, n, t)).collect();
    songs.sort();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.lyrics_server = fake_lrclib();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == songs.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    let todo = |p: &Player| {
        let mut v = p.scanner.lyrics_win.as_ref().map(|w| w.todo.clone()).unwrap_or_default();
        v.sort();
        v
    };
    // the album card's right-click menu
    p.go(Page::Albums);
    let texts = settle(&ctx, &mut p);
    let card = texts.iter().find(|(t, r)| t == "In Order" && r.left() > 200.0).map(|(_, r)| *r).expect("the album's card");
    get_lyrics_from_menu(&ctx, &mut p, pos2(card.center().x, card.top() - 60.0), true);
    assert_eq!(todo(&p), songs, "the window lists every song of the album");
    let t0 = Instant::now();
    while p.scanner.lyrics_win.as_ref().is_some_and(|w| w.running) {
        assert!(t0.elapsed() < Duration::from_secs(60), "the lookups did not end");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    p.scanner.lyrics_win = None;
    // the album page's "…" menu
    let key = p.lib.albums.iter().find(|a| a.title == "In Order").map(|a| a.key.clone()).unwrap();
    p.go(Page::Album(key));
    run(&ctx, &mut p, vec![]);
    let more = p.album_more_rect.expect("the album page's … button");
    get_lyrics_from_menu(&ctx, &mut p, more.center(), false);
    assert_eq!(todo(&p), songs, "the same from the album page");
    let t0 = Instant::now();
    while p.scanner.lyrics_win.as_ref().is_some_and(|w| w.running) {
        assert!(t0.elapsed() < Duration::from_secs(60), "the lookups did not end");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(p);
    std::env::remove_var(realhires::lyrics::INTERVAL_ENV);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Right-clicks the song `title` in the page's list and clicks `item` in its menu.
fn song_menu_item(ctx: &egui::Context, p: &mut Player, title: &str, item: &str) {
    let texts = settle(ctx, p);
    let row = texts.iter().rev().find(|(t, r)| t == title && r.left() > 200.0).map(|(_, r)| r.center()).expect("the song's row");
    get_item(ctx, p, row, item);
}

fn get_item(ctx: &egui::Context, p: &mut Player, at: Pos2, item: &str) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed: false, modifiers: Default::default() }]);
    let texts = settle(ctx, p);
    let at = texts.iter().rev().find(|(t, _)| t == item).map(|(_, r)| r.center());
    let at = at.unwrap_or_else(|| panic!("no {item} in the menu: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()));
    click(ctx, p, at);
}

#[test]
fn instrumental_26_mark_a_song_by_hand() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-instrumental26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let songs: Vec<String> = TITLES.iter().enumerate().map(|(n, t)| song(&music, n, t)).collect();
    // "Second" has plain lyrics already
    let txt = realhires::lyrics::sidecar(&songs[1], ".txt");
    std::fs::write(&txt, "Words of the second song\n").unwrap();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == songs.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    let key = p.lib.albums.iter().find(|a| a.title == "In Order").map(|a| a.key.clone()).unwrap();
    p.go(Page::Album(key));
    let lrc = realhires::lyrics::sidecar(&songs[0], ".lrc");
    let gen = p.scanner.lyrics_gen;
    song_menu_item(&ctx, &mut p, "First", "Mark as Instrumental");
    assert_eq!(std::fs::read_to_string(&lrc).unwrap(), format!("{}\n", realhires::lyrics::INSTRUMENTAL_LRC), "LRCGET's mark");
    assert!(p.scanner.lyrics_gen > gen, "the lyrics are read again");
    assert!(p.scanner.info.is_none(), "{:?}", p.scanner.info);
    assert_eq!(realhires::lyrics::read_lyrics_file(&songs[0]).map(|x| x.0), Some(realhires::lyrics::Status::Instrumental));
    // again: it says so and changes nothing
    song_menu_item(&ctx, &mut p, "First", "Mark as Instrumental");
    assert_eq!(p.scanner.info.take().map(|i| i.1), Some("This song is already marked instrumental.".to_string()));
    // a song with lyrics is never marked: its .txt stays, no .lrc appears
    song_menu_item(&ctx, &mut p, "Second", "Mark as Instrumental");
    let said = p.scanner.info.take().map(|i| i.1).unwrap_or_default();
    assert!(said.starts_with("This song has lyrics, so it was not marked instrumental"), "{said}");
    assert_eq!(std::fs::read_to_string(&txt).unwrap(), "Words of the second song\n");
    assert!(!std::path::Path::new(&realhires::lyrics::sidecar(&songs[1], ".lrc")).exists());
    // Japanese
    i18n::set_thread_language("日本語");
    assert_eq!(tr!("Mark as Instrumental"), "インストゥルメンタルとして印を付ける");
    i18n::set_thread_language("en");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
