//! 2.28 in the egui player (the test; Rust app only), headlessly in a 1024 x 768 window like
//! the CI runners' screens: audiobooks and the Instrumental playlist (`autolists.rs`).
//!
//! A song whose genre is Spoken Word is an audiobook: it is on the Audiobooks page and not on
//! All Songs, nor in Play of the whole library.  Two chosen songs added with Add to
//! Audiobooks follow it (kept in player.json), and Remove from Audiobooks brings the spoken
//! one back to All Songs.  Mark as Instrumental on two chosen songs marks both, the
//! Instrumental page lists them, and marking them again takes the marks off.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::collections::HashSet;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;
/// (title, genre)
const SONGS: [(&str, &str); 4] = [("Alpha", "Pop"), ("Bravo", "Pop"), ("Charlie", "Pop"), ("Story Hour", "Spoken Word")];

fn song(dir: &std::path::Path, n: usize, title: &str, genre: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{n:02}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=2", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Band".to_string(), "album=Album".to_string(), format!("track={}", n + 1), format!("genre={genre}")];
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

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..3 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn press(at: Pos2, b: PointerButton, pressed: bool, modifiers: egui::Modifiers) -> Event {
    Event::PointerButton { pos: at, button: b, pressed, modifiers }
}

fn click_mod(ctx: &egui::Context, p: &mut Player, at: Pos2, b: PointerButton, m: egui::Modifiers) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::ModifiersChanged(m), press(at, b, true, m)]);
    run(ctx, p, vec![press(at, b, false, m)]);
    run(ctx, p, vec![Event::ModifiersChanged(egui::Modifiers::NONE)]);
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    click_mod(ctx, p, at, PointerButton::Primary, egui::Modifiers::NONE);
    run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
}

/// The middle of the row of the song titled `title` in the page's list.
fn row(side: Rect, t: &[(String, Rect)], title: &str) -> Pos2 {
    t.iter()
        .filter(|(s, r)| s == title && r.left() >= side.right() && r.top() > 60.0 && r.bottom() < H - 70.0)
        .map(|(_, r)| r.center())
        .next()
        .unwrap_or_else(|| panic!("no row of {title}: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>()))
}

fn text_at(t: &[(String, Rect)], s: &str) -> Pos2 {
    t.iter().rev().find(|(x, _)| x == s).unwrap_or_else(|| panic!("{s:?} is not shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>())).1.center()
}

/// The titles of the page's songs (as Play with nothing playing takes them).
fn titles(p: &Player) -> Vec<String> {
    let mut v: Vec<String> = p.page_songs().iter().filter_map(|x| p.lib.track(x)).map(|t| t.display_title()).collect();
    v.sort();
    v
}

/// Chooses the songs `a` and `b` of the page (a click, then a Ctrl/Cmd-click), right-clicks
/// `b` and clicks `item` in the chosen songs' menu.
fn chosen_menu_item(ctx: &egui::Context, p: &mut Player, a: &str, b: &str, item: &str) {
    let t = settle(ctx, p);
    let side = p.layout_ui.sidebar_rect.expect("the sidebar");
    click(ctx, p, row(side, &t, a));
    click_mod(ctx, p, row(side, &t, b), PointerButton::Primary, egui::Modifiers::COMMAND);
    assert_eq!(p.selected_songs.len(), 2);
    click_mod(ctx, p, row(side, &t, b), PointerButton::Secondary, egui::Modifiers::NONE);
    let m = settle(ctx, p);
    assert!(m.iter().any(|(s, _)| s == "2 songs chosen"), "{:?}", m.iter().map(|x| &x.0).collect::<Vec<_>>());
    click(ctx, p, text_at(&m, item));
    settle(ctx, p);
}

#[test]
fn autolists_228_audiobooks_and_the_instrumental_playlist() {
    use realhires::lyrics::{read_lyrics_file, Status};
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-autolists228-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let files: Vec<String> = SONGS.iter().enumerate().map(|(n, (t, g))| song(&music, n, t, g)).collect();
    let ctx = egui::Context::default();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == SONGS.len() && !p.library_updating());

    // ---- the spoken song is an audiobook: on Audiobooks, not on All Songs or in Play of the library
    p.go(Page::AllSongs);
    settle(&ctx, &mut p);
    assert_eq!(titles(&p), ["Alpha", "Bravo", "Charlie"]);
    p.go(Page::Library);
    assert_eq!(titles(&p), ["Alpha", "Bravo", "Charlie"], "the whole library without the audiobooks");
    let entries: Vec<String> = p.library_entries().iter().map(|e| e.name.clone()).collect();
    assert!(entries.iter().any(|e| e == "Audiobooks") && entries.iter().any(|e| e == "Instrumental"), "{entries:?}");
    p.go(Page::Audiobooks);
    let t = settle(&ctx, &mut p);
    assert_eq!(titles(&p), ["Story Hour"]);
    assert!(t.iter().any(|(s, _)| s == "Audiobooks"), "the page's title");
    // 2.30 (issue #13 1bm): as covers of their albums, as the Albums page shows them, not as a
    // list of songs
    let side = p.layout_ui.sidebar_rect.expect("the sidebar");
    assert!(t.iter().any(|(s, r)| s == "Album" && r.left() >= side.right()), "the album's cover: {t:?}");
    assert!(!t.iter().any(|(s, _)| s == "Story Hour"), "no list of songs");
    click(&ctx, &mut p, row(side, &t, "Album"));
    settle(&ctx, &mut p);
    assert!(matches!(p.page, Page::Album(_)), "a click opens the album: {:?}", p.page);

    // ---- two chosen songs added to the audiobooks
    p.go(Page::AllSongs);
    chosen_menu_item(&ctx, &mut p, "Alpha", "Bravo", "Add to Audiobooks");
    assert_eq!(titles(&p), ["Charlie"]);
    p.go(Page::Audiobooks);
    settle(&ctx, &mut p);
    assert_eq!(titles(&p), ["Alpha", "Bravo", "Story Hour"]);
    let saved = playerstate::load(None);
    assert_eq!(saved.audiobooks.get(&files[0]), Some(&true), "kept in player.json");
    // the spoken one taken out of the audiobooks (from its album's page): back on All Songs
    p.selected_songs.clear();
    let key = p.lib.album_of(&files[3]).unwrap().key.clone();
    p.go(Page::Album(key));
    let t = settle(&ctx, &mut p);
    let side = p.layout_ui.sidebar_rect.expect("the sidebar");
    click_mod(&ctx, &mut p, row(side, &t, "Story Hour"), PointerButton::Secondary, egui::Modifiers::NONE);
    let m = settle(&ctx, &mut p);
    click(&ctx, &mut p, text_at(&m, "Remove from Audiobooks"));
    p.go(Page::Audiobooks);
    settle(&ctx, &mut p);
    assert_eq!(titles(&p), ["Alpha", "Bravo"]);
    p.go(Page::AllSongs);
    settle(&ctx, &mut p);
    assert_eq!(titles(&p), ["Charlie", "Story Hour"]);
    assert_eq!(playerstate::load(None).audiobooks.get(&files[3]), Some(&false));

    // ---- Mark as Instrumental on two chosen songs, the Instrumental page, then the marks off
    p.go(Page::Instrumental);
    run_until(&ctx, &mut p, "the marks read", |p| !p.instrumental_reading());
    assert!(titles(&p).is_empty());
    p.go(Page::AllSongs);
    chosen_menu_item(&ctx, &mut p, "Charlie", "Story Hour", "Mark as Instrumental");
    run_until(&ctx, &mut p, "the songs marked", |p| p.instrumental_rx.is_none());
    assert_eq!(p.scanner.info.take().map(|i| i.1).as_deref(), Some("Marked 2 songs as instrumental."));
    for n in [2, 3] {
        assert_eq!(read_lyrics_file(&files[n]).map(|x| x.0), Some(Status::Instrumental), "{}", SONGS[n].0);
    }
    p.go(Page::Instrumental);
    run_until(&ctx, &mut p, "the Instrumental playlist", |p| p.instrumental_songs().len() == 2);
    settle(&ctx, &mut p);
    assert_eq!(titles(&p), ["Charlie", "Story Hour"]);
    p.go(Page::AllSongs);
    chosen_menu_item(&ctx, &mut p, "Charlie", "Story Hour", "Mark as Instrumental");
    run_until(&ctx, &mut p, "the marks taken off", |p| p.instrumental_rx.is_none());
    assert_eq!(p.scanner.info.take().map(|i| i.1).as_deref(), Some("Every chosen song was marked instrumental, so the marks were taken off."));
    run_until(&ctx, &mut p, "the Instrumental playlist emptied", |p| p.instrumental_songs().is_empty());
    let gone: HashSet<Option<Status>> = [2, 3].iter().map(|&n| read_lyrics_file(&files[n]).map(|x| x.0)).collect();
    assert_eq!(gone, HashSet::from([None]));

    // ---- Japanese
    i18n::set_thread_language("日本語");
    for t in ["Audiobooks", "Instrumental", "Add to Audiobooks", "Remove from Audiobooks"] {
        assert_ne!(i18n::tr(t), t, "{t} has Japanese");
    }
    i18n::set_thread_language("en");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
