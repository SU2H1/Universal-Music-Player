//! 2.6 item 1r in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: Get lyrics… in an album's menu (its card's right
//! click and the album page's "…") opens Download synced lyrics for every song of the album.
//! 2.6 item 1m: Mark as Instrumental in a song's menu saves LRCGET's mark, never over lyrics.
//! 2.6.1 item 1bb: Mark as Instrumental in an album's menu marks every song without lyrics.
//! 2.6 item 1g: Paste Lyrics… in a song's menu: the song's lyrics pasted or typed (starting
//! as the lyrics it has), saved as synced or plain lyrics, back into their own file.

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

/// 2.6 (1e): Paste Lyrics… and Edit Lyrics… of a song are on the Lyrics tab of its
/// Properties: open them from the song's row (a Properties window still open is closed
/// first), show the tab, and click `item` there.
fn lyrics_tab_item(ctx: &egui::Context, p: &mut Player, title: &str, item: &str) {
    p.edit_info = None;
    p.prop_view = None;
    song_menu_item(ctx, p, title, "Properties…");
    p.edit_info.as_mut().expect("Properties").tab = crate::editinfo::PropTab::Lyrics;
    let t0 = Instant::now();
    let mut last = None;
    loop {
        run(ctx, p, vec![]);
        let at = p.prop_view.as_ref().filter(|v| v.lyrics.is_some()).and_then(|v| v.buttons.iter().find(|(t, _)| *t == item).map(|(_, r)| r.center()));
        // (where it stays: the window grows to the lyrics when they arrive)
        if at.is_some() && at == last {
            click(ctx, p, at.unwrap());
            return;
        }
        last = at;
        assert!(t0.elapsed() < Duration::from_secs(20), "no {item} on the Lyrics tab");
        std::thread::sleep(Duration::from_millis(10));
    }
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
    // 2.28 (the user's ask): again, the mark is taken off; the .lrc goes to the Trash
    song_menu_item(&ctx, &mut p, "First", "Mark as Instrumental");
    assert_eq!(p.scanner.info.take().map(|i| i.1), Some("This song was marked instrumental, so the mark was taken off.".to_string()));
    assert!(!std::path::Path::new(&lrc).exists(), "the mark's file is gone");
    assert_eq!(realhires::lyrics::read_lyrics_file(&songs[0]), None);
    // and marked once more
    song_menu_item(&ctx, &mut p, "First", "Mark as Instrumental");
    assert_eq!(realhires::lyrics::read_lyrics_file(&songs[0]).map(|x| x.0), Some(realhires::lyrics::Status::Instrumental));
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

/// Opens a menu with a right click (`right`) or a click at `at`, and clicks `item` in it.
fn menu_item(ctx: &egui::Context, p: &mut Player, at: Pos2, right: bool, item: &str) {
    let which = if right { PointerButton::Secondary } else { PointerButton::Primary };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: which, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: which, pressed: false, modifiers: Default::default() }]);
    let texts = settle(ctx, p);
    let at = texts.iter().rev().find(|(t, _)| t == item).map(|(_, r)| r.center());
    click(ctx, p, at.unwrap_or_else(|| panic!("no {item} in the menu: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>())));
}

#[test]
fn instrumental_26_mark_a_whole_album() {
    use crate::player::{album_marked_summary, Marked};
    use realhires::lyrics::{read_lyrics_file, sidecar, Status, INSTRUMENTAL_LRC};
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-albuminstrumental26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let songs: Vec<String> = TITLES.iter().enumerate().map(|(n, t)| song(&music, n, t)).collect();
    // "Second" has plain lyrics, "Third" is marked already
    let txt = sidecar(&songs[1], ".txt");
    std::fs::write(&txt, "Words of the second song\n").unwrap();
    std::fs::write(sidecar(&songs[2], ".lrc"), format!("{INSTRUMENTAL_LRC}\n")).unwrap();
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
    let wait = |ctx: &egui::Context, p: &mut Player| {
        let t0 = Instant::now();
        while p.instrumental_rx.is_some() {
            assert!(t0.elapsed() < Duration::from_secs(30), "the songs were not marked");
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    // the album card's right-click menu
    p.go(Page::Albums);
    let texts = settle(&ctx, &mut p);
    let card = texts.iter().find(|(t, r)| t == "In Order" && r.left() > 200.0).map(|(_, r)| *r).expect("the album's card");
    let gen = p.scanner.lyrics_gen;
    menu_item(&ctx, &mut p, pos2(card.center().x, card.top() - 60.0), true, "Mark as Instrumental");
    wait(&ctx, &mut p);
    for n in [0, 3, 4] {
        assert_eq!(std::fs::read_to_string(sidecar(&songs[n], ".lrc")).unwrap(), format!("{INSTRUMENTAL_LRC}\n"), "{}", TITLES[n]);
        assert_eq!(read_lyrics_file(&songs[n]).map(|x| x.0), Some(Status::Instrumental));
    }
    assert!(p.scanner.lyrics_gen > gen, "the lyrics are read again");
    // the song with lyrics keeps them, and no .lrc appears
    assert_eq!(std::fs::read_to_string(&txt).unwrap(), "Words of the second song\n");
    assert!(!std::path::Path::new(&sidecar(&songs[1], ".lrc")).exists());
    assert_eq!(
        p.scanner.info.take().map(|i| i.1).as_deref(),
        Some(
            "Marked 3 songs of this album as instrumental. 1 song was marked already. 1 song has lyrics, so it was \
             not marked; its lyrics stay as they are."
        )
    );
    // the album page's "…" menu: nothing left to mark
    let key = p.lib.albums.iter().find(|a| a.title == "In Order").map(|a| a.key.clone()).unwrap();
    p.go(Page::Album(key));
    run(&ctx, &mut p, vec![]);
    let more = p.album_more_rect.expect("the album page's … button");
    menu_item(&ctx, &mut p, more.center(), false, "Mark as Instrumental");
    wait(&ctx, &mut p);
    assert_eq!(
        p.scanner.info.take().map(|i| i.1).as_deref(),
        Some(
            "No song of this album was marked as instrumental. 4 songs were marked already. 1 song has lyrics, so it \
             was not marked; its lyrics stay as they are."
        )
    );
    // 2.28: every song without lyrics marked now, so the album's menu takes the marks off
    std::fs::remove_file(&txt).unwrap();
    menu_item(&ctx, &mut p, more.center(), false, "Mark as Instrumental");
    wait(&ctx, &mut p);
    assert_eq!(
        p.scanner.info.take().map(|i| i.1).as_deref(),
        Some("Marked 1 song of this album as instrumental. 4 songs were marked already."),
        "a song without the mark (Second, its lyrics deleted) is marked first"
    );
    menu_item(&ctx, &mut p, more.center(), false, "Mark as Instrumental");
    wait(&ctx, &mut p);
    assert_eq!(p.scanner.info.take().map(|i| i.1).as_deref(), Some("Every song of this album was marked instrumental, so the marks were taken off."));
    for s in &songs {
        assert_eq!(read_lyrics_file(s), None, "{s}");
    }
    // every song marked; a failure names the first one's reason
    let s = |m: Marked| (String::new(), m);
    assert_eq!(album_marked_summary(&[s(Marked::Already), s(Marked::Already)], true), "Every song of this album is already marked instrumental.");
    assert_eq!(
        album_marked_summary(&[s(Marked::Saved), s(Marked::Failed("Could not save a.lrc: denied".into())), s(Marked::Failed("b".into()))], true),
        "Marked 1 song of this album as instrumental. 2 songs could not be marked; the first: Could not save a.lrc: denied"
    );
    // Japanese
    i18n::set_thread_language("日本語");
    let ja = album_marked_summary(&[s(Marked::Saved), s(Marked::Saved), s(Marked::HasLyrics), s(Marked::Already)], true);
    assert!(!ja.contains("song") && ja.contains('2'), "{ja}");
    i18n::set_thread_language("en");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Clicks the window's button `label` (the last text drawn with it).
fn button_in_window(ctx: &egui::Context, p: &mut Player, label: &str) {
    let texts = settle(ctx, p);
    let at = texts.iter().rev().find(|(t, _)| t == label).map(|(_, r)| r.center());
    click(ctx, p, at.unwrap_or_else(|| panic!("no {label}: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>())));
}

#[test]
fn paste_26_lyrics_pasted_or_typed() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-paste26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let songs: Vec<String> = TITLES.iter().enumerate().map(|(n, t)| song(&music, n, t)).collect();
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
    // a song without lyrics: an empty window; synced text is saved as an .lrc
    lyrics_tab_item(&ctx, &mut p, "First", "Paste Lyrics…");
    let w = p.paste_win.as_ref().expect("the Paste Lyrics window");
    assert_eq!((w.path.as_str(), w.text.as_str()), (songs[0].as_str(), ""));
    let texts = settle(&ctx, &mut p);
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H));
    let save = texts.iter().rev().find(|(t, _)| t == "Save").map(|(_, r)| *r).expect("Save");
    assert!(screen.contains_rect(save), "the window fits the screen");
    let gen = p.scanner.lyrics_gen;
    p.paste_win.as_mut().unwrap().text = "[00:01.00] Hello there\n[00:03.50] Goodbye now\n".into();
    button_in_window(&ctx, &mut p, "Save");
    assert!(p.paste_win.is_none(), "closed after saving");
    assert!(p.scanner.lyrics_gen > gen, "the lyrics are read again");
    let lrc = realhires::lyrics::sidecar(&songs[0], ".lrc");
    assert_eq!(std::fs::read_to_string(&lrc).unwrap(), "[00:01.00] Hello there\n[00:03.50] Goodbye now\n");
    // opened again it starts with those lyrics; plain words go back into the same file
    lyrics_tab_item(&ctx, &mut p, "First", "Paste Lyrics…");
    assert!(p.paste_win.as_ref().unwrap().text.contains("[00:01.00] Hello there"));
    p.paste_win.as_mut().unwrap().text = "Just plain words".into();
    button_in_window(&ctx, &mut p, "Save");
    assert_eq!(std::fs::read_to_string(&lrc).unwrap(), "Just plain words\n");
    assert!(!std::path::Path::new(&realhires::lyrics::sidecar(&songs[0], ".txt")).exists(), "no second file");
    // a song with a .txt: it starts with them; synced text is written into it, read as synced
    lyrics_tab_item(&ctx, &mut p, "Second", "Paste Lyrics…");
    assert_eq!(p.paste_win.as_ref().unwrap().text.trim(), "Words of the second song");
    p.paste_win.as_mut().unwrap().text = "[00:02.00] Second, now in time".into();
    button_in_window(&ctx, &mut p, "Save");
    assert_eq!(std::fs::read_to_string(&txt).unwrap(), "[00:02.00] Second, now in time\n");
    assert_eq!(realhires::lyrics::read_lyrics_file(&songs[1]).map(|x| x.0), Some(realhires::lyrics::Status::Synced));
    // Cancel keeps everything as it was
    lyrics_tab_item(&ctx, &mut p, "Second", "Paste Lyrics…");
    p.paste_win.as_mut().unwrap().text = "Something else".into();
    button_in_window(&ctx, &mut p, "Cancel");
    assert!(p.paste_win.is_none());
    assert_eq!(std::fs::read_to_string(&txt).unwrap(), "[00:02.00] Second, now in time\n");
    // a song with plain words typed: a .txt (Settings → Lyrics' default), never an empty save
    lyrics_tab_item(&ctx, &mut p, "Third", "Paste Lyrics…");
    button_in_window(&ctx, &mut p, "Save");
    assert!(p.paste_win.is_some(), "Save does nothing without text");
    p.paste_win.as_mut().unwrap().text = "Third words".into();
    button_in_window(&ctx, &mut p, "Save");
    assert_eq!(std::fs::read_to_string(realhires::lyrics::sidecar(&songs[2], ".txt")).unwrap(), "Third words\n");
    i18n::set_thread_language("日本語");
    assert_eq!(tr!("Paste Lyrics…"), "歌詞を貼り付け…");
    i18n::set_thread_language("en");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.6 item 1ap: Edit Lyrics… edits a song's lyrics line by line (times and words, lines
/// added and removed, a line timed to the playing position), keeps the file's tags, saves the
/// lines in the order of their times back into the file they came from, and turns plain
/// lyrics into synced ones and the other way round.
#[test]
fn edit_lyrics_26_line_by_line() {
    use crate::editlyrics::{parse_time, Line};
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-editlyrics26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let songs: Vec<String> = TITLES.iter().enumerate().map(|(n, t)| song(&music, n, t)).collect();
    let lrc = realhires::lyrics::sidecar(&songs[0], ".lrc");
    std::fs::write(&lrc, "[ar: Steady]\n[00:05.00] Second line\n[00:01.00] First line\n").unwrap();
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

    // ---- synced lyrics as lines in the order of their times, the tag kept aside
    lyrics_tab_item(&ctx, &mut p, "First", "Edit Lyrics…");
    let w = p.edit_lyrics_win.as_ref().expect("the Edit Lyrics window");
    assert!(w.synced && w.file.as_deref() == Some(lrc.as_str()));
    assert_eq!(w.tags, ["[ar: Steady]"]);
    assert_eq!(
        w.lines,
        [Line { time: "00:01.00".into(), text: "First line".into() }, Line { time: "00:05.00".into(), text: "Second line".into() }]
    );
    let texts = settle(&ctx, &mut p);
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H));
    let save = texts.iter().rev().find(|(t, _)| t == "Save").map(|(_, r)| *r).expect("Save");
    assert!(screen.contains_rect(save), "the window fits the screen");
    let rows = p.edit_lyrics_win.as_ref().unwrap().rows.clone();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.clock.is_none()), "no clock for a song that is not playing");
    assert!(rows[0].time.right() <= rows[0].text.left() && rows[0].text.right() <= rows[0].insert.left() && rows[0].insert.right() <= rows[0].remove.left());
    // + after the first line: a line at its time; × on the last; Add Line at the end
    click(&ctx, &mut p, rows[0].insert.center());
    settle(&ctx, &mut p);
    assert_eq!(p.edit_lyrics_win.as_ref().unwrap().lines[1], Line { time: "00:01.00".into(), text: String::new() });
    let rows = p.edit_lyrics_win.as_ref().unwrap().rows.clone();
    click(&ctx, &mut p, rows[2].remove.center());
    settle(&ctx, &mut p);
    let add = p.edit_lyrics_win.as_ref().unwrap().add_line.expect("Add Line");
    click(&ctx, &mut p, add.center());
    settle(&ctx, &mut p);
    {
        let w = p.edit_lyrics_win.as_mut().unwrap();
        assert_eq!(w.lines.len(), 3, "{:?}", w.lines);
        w.lines[0].text = "First line, changed".into();
        w.lines[1] = Line { time: "0:3.5".into(), text: "Inserted".into() };
        w.lines[2].time = "later".into();
    }
    // a time that cannot be read: it says which line, and nothing is saved
    button_in_window(&ctx, &mut p, "Save");
    let err = p.edit_lyrics_win.as_ref().expect("still open").error.clone();
    assert!(err.starts_with("Line 3 has no time that can be read"), "{err}");
    assert!(std::fs::read_to_string(&lrc).unwrap().contains("Second line"));
    p.edit_lyrics_win.as_mut().unwrap().lines[2] = Line { time: "00:00.50".into(), text: "Before everything".into() };
    let gen = p.scanner.lyrics_gen;
    button_in_window(&ctx, &mut p, "Save");
    assert!(p.edit_lyrics_win.is_none(), "closed after saving");
    assert!(p.scanner.lyrics_gen > gen, "the lyrics are read again");
    assert_eq!(
        std::fs::read_to_string(&lrc).unwrap(),
        "[ar: Steady]\n[00:00.50] Before everything\n[00:01.00] First line, changed\n[00:03.50] Inserted\n"
    );

    // ---- plain lyrics in a .txt: turned into synced ones, timed, written back into it
    lyrics_tab_item(&ctx, &mut p, "Second", "Edit Lyrics…");
    let w = p.edit_lyrics_win.as_ref().unwrap();
    assert!(!w.synced && w.plain == "Words of the second song");
    button_in_window(&ctx, &mut p, "Synced (with times)");
    let w = p.edit_lyrics_win.as_mut().unwrap();
    assert!(w.synced);
    assert_eq!(w.lines, [Line { time: "00:00.00".into(), text: "Words of the second song".into() }]);
    w.lines[0].time = "00:02.50".into();
    button_in_window(&ctx, &mut p, "Save");
    assert_eq!(std::fs::read_to_string(&txt).unwrap(), "[00:02.50] Words of the second song\n");
    assert_eq!(realhires::lyrics::read_lyrics_file(&songs[1]).map(|x| x.0), Some(realhires::lyrics::Status::Synced));
    // and back to plain: the times go
    lyrics_tab_item(&ctx, &mut p, "Second", "Edit Lyrics…");
    button_in_window(&ctx, &mut p, "Plain text");
    assert_eq!(p.edit_lyrics_win.as_ref().unwrap().plain, "Words of the second song");
    button_in_window(&ctx, &mut p, "Cancel");
    assert!(p.edit_lyrics_win.is_none());
    assert_eq!(std::fs::read_to_string(&txt).unwrap(), "[00:02.50] Words of the second song\n", "Cancel saves nothing");

    // ---- a song without lyrics: one empty line, never an empty save; plain words go into a .txt
    lyrics_tab_item(&ctx, &mut p, "Third", "Edit Lyrics…");
    button_in_window(&ctx, &mut p, "Save");
    assert_eq!(p.edit_lyrics_win.as_ref().expect("still open").error, "There are no lyrics to save.");
    button_in_window(&ctx, &mut p, "Plain text");
    p.edit_lyrics_win.as_mut().unwrap().plain = "Third words".into();
    button_in_window(&ctx, &mut p, "Save");
    assert_eq!(std::fs::read_to_string(realhires::lyrics::sidecar(&songs[2], ".txt")).unwrap(), "Third words\n");

    // ---- while the song plays, a line's clock sets its time to the playing position
    p.play_list(songs.clone(), Some(&songs[0]), "In Order");
    let t0 = Instant::now();
    while p.engine.position().unwrap_or(0.0) < 0.4 {
        assert!(t0.elapsed() < Duration::from_secs(30), "timed out waiting for playback");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    p.toggle_play();
    lyrics_tab_item(&ctx, &mut p, "First", "Edit Lyrics…");
    settle(&ctx, &mut p);
    let clock = p.edit_lyrics_win.as_ref().unwrap().rows[0].clock.expect("a clock for the song playing");
    let pos = p.engine.position().unwrap();
    click(&ctx, &mut p, clock.center());
    let ms = parse_time(&p.edit_lyrics_win.as_ref().unwrap().lines[0].time).expect("a time");
    assert!((ms as f64 / 1000.0 - pos).abs() < 0.1 && ms > 0, "{ms} ms at {pos} s");
    button_in_window(&ctx, &mut p, "Cancel");

    i18n::set_thread_language("日本語");
    assert_eq!(tr!("Edit Lyrics…"), "歌詞を編集…");
    assert_eq!(tr!("Add Line"), "行を追加");
    i18n::set_thread_language("en");
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
