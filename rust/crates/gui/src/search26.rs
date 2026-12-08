//! 2.6 item 2 in the egui player (the tests; built in the Rust app only, as the user
//! decided on 2026-12-03), headlessly in a 1024 x 768 window like the CI runners' screens.
//!
//! 2: the Search page matches with `textmatch` (every word typed, in any order, case,
//! accents and punctuation ignored) and shows the artists, albums, genres and (2.6.1, 1ba)
//! composers whose names match, each opening its page, above one list of the songs whose title, artist, album,
//! album artist, genre or composer match ("feat." in a title included).  The results are
//! worked out once per words and library, not in every frame.  The artists are tiles as
//! large as the album jackets (issue #13, 2.6.0).

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// The songs: (title, artist, album, genre).
const SONGS: [(&str, &str, &str, &str); 3] = [
    ("Blinding Lights", "The Weeknd", "After Hours", "Synth-pop"),
    ("Starboy (feat. The Weeknd)", "Daft Punk", "Starboy", "Electronic"),
    ("Velvet", "Smooth Band", "Smooth", "R&B"),
];

fn song(dir: &std::path::Path, n: usize, (title, artist, album, genre): (&str, &str, &str, &str)) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{n}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=120", 300 + 40 * n);
    let mut meta = vec![
        format!("title={title}"),
        format!("artist={artist}"),
        format!("album={album}"),
        format!("track={}", n + 1),
        format!("genre={genre}"),
    ];
    if n == 0 {
        meta.push("composer=Max Martin".to_string()); // 2.6.1 (1ba): the Composers row
    }
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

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

/// A player with the songs read into its library; the songs' paths.
fn player(ctx: &egui::Context, tmp: &std::path::Path) -> (Player, Vec<String>) {
    let music = tmp.join("Music");
    let paths: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    (p, paths)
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

/// A few frames (windows and grids settle), then the texts drawn.
fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn names(texts: &[(String, Rect)]) -> Vec<&str> {
    texts.iter().map(|(t, _)| t.as_str()).collect()
}

fn has(texts: &[(String, Rect)], s: &str) -> bool {
    texts.iter().any(|(t, _)| t == s)
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
}

/// A click: the press and the release in separate frames, then the pointer away.
fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(at, true)]);
    run(ctx, p, vec![button(at, false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

/// Types `text` into the search bar as the app takes it (after its pause): the Search page.
fn search(ctx: &egui::Context, p: &mut Player, text: &str) -> Vec<(String, Rect)> {
    p.search = text.into();
    p.search_due = Some(Instant::now());
    let t = settle(ctx, p);
    assert_eq!((p.page.clone(), p.search_query.as_str()), (Page::Search, text));
    t
}

/// The names of the Artists or Genres row as drawn, and where.
fn links(p: &Player, kind: &str) -> Vec<(String, Rect)> {
    p.search_memo.links.iter().filter(|l| l.0 == kind).map(|l| (l.1.clone(), l.2)).collect()
}

fn link_names(p: &Player, kind: &str) -> Vec<String> {
    links(p, kind).into_iter().map(|l| l.0).collect()
}

fn songs_found(p: &mut Player) -> Vec<String> {
    let mut v = p.search_hits().songs.clone();
    v.sort();
    v
}

fn albums_found(p: &mut Player) -> Vec<String> {
    let hits = p.search_hits();
    hits.albums.iter().map(|a| p.lib.albums[*a].title.clone()).collect()
}

#[test]
fn search_26_finds_artists_albums_genres_and_featured_songs() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-search26-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let (mut p, paths) = player(&ctx, &tmp);
    let (blinding, starboy) = (paths[0].clone(), paths[1].clone());

    // ---- "weeknd": the artist, the album by the artist, the song and the song featuring them
    let t = search(&ctx, &mut p, "weeknd");
    assert!(link_names(&p, "artists").contains(&"The Weeknd".to_string()), "{:?}", p.search_memo.links);
    assert!(link_names(&p, "genres").is_empty(), "{:?}", p.search_memo.links);
    // the artist is a tile as large as the album jackets, with its album and song counts under
    // the covers, as on the Artists page (issue #13: it was a button with the name)
    let tile = links(&p, "artists").into_iter().find(|l| l.0 == "The Weeknd").expect("The Weeknd").1;
    let jacket = crate::pages::SEARCH_TILE;
    assert!((tile.width() - jacket).abs() < 0.5 && tile.height() > jacket + 30.0, "{tile:?}");
    let counts = t.iter().find(|(s, r)| s.contains("album") && s.contains("song") && tile.contains(r.center()));
    assert!(counts.is_some(), "{tile:?} {:?}", names(&t));
    let album_tile = t.iter().find(|(s, _)| s == "After Hours").expect("the album").1;
    assert!(album_tile.top() > tile.bottom(), "the Albums row is below the artists: {tile:?} {album_tile:?}");
    // (the sidebar has "Artists", "Albums" and "Genres" too: the rows are checked by their links)
    assert!(has(&t, "The Weeknd") && has(&t, "After Hours"), "{:?}", names(&t));
    let mut want = vec![blinding.clone(), starboy.clone()];
    want.sort();
    assert_eq!(songs_found(&mut p), want);
    assert_eq!(albums_found(&mut p), ["After Hours"]);
    assert!(has(&t, "Blinding Lights"), "{:?}", names(&t));
    assert!(t.iter().any(|(s, _)| s.starts_with("Starboy (feat")), "{:?}", names(&t));
    assert!(!has(&t, "Velvet"), "{:?}", names(&t));
    // worked out once, not in every frame
    let computed = p.search_memo.computed;
    settle(&ctx, &mut p);
    assert_eq!(p.search_memo.computed, computed, "the results were worked out again in a frame");

    // ---- the words in any order, in any case
    let t = search(&ctx, &mut p, "LIGHTS blinding");
    assert_eq!(songs_found(&mut p), [blinding.clone()]);
    assert!(has(&t, "Blinding Lights") && !has(&t, "Velvet"), "{:?}", names(&t));
    assert!(link_names(&p, "artists").is_empty() && link_names(&p, "genres").is_empty(), "{:?}", p.search_memo.links);

    // ---- "synth": the genre (with its number of songs) and its song
    let t = search(&ctx, &mut p, "synth");
    assert_eq!(link_names(&p, "genres"), ["Synth-pop"]);
    assert!(has(&t, "Synth-pop") && has(&t, "1 song"), "{:?}", names(&t));
    assert_eq!(songs_found(&mut p), [blinding.clone()]);
    assert!(has(&t, "Blinding Lights"), "{:?}", names(&t));
    let genre = links(&p, "genres")[0].1;
    click(&ctx, &mut p, genre.center());
    assert_eq!(p.page, Page::Group("genres", "Synth-pop".into()));

    // ---- 2.6.1 (1ba): "martin": the composer (with its number of songs) and its song
    let t = search(&ctx, &mut p, "martin");
    assert_eq!(link_names(&p, "composers"), ["Max Martin"]);
    assert!(has(&t, "Composers") && has(&t, "Max Martin") && has(&t, "1 song"), "{:?}", names(&t));
    assert_eq!(songs_found(&mut p), [blinding.clone()]);
    let composer = links(&p, "composers")[0].1;
    click(&ctx, &mut p, composer.center());
    assert_eq!(p.page, Page::Group("composers", "Max Martin".into()));

    // ---- the artist opens its page, as the Artists page's cards do
    search(&ctx, &mut p, "the weeknd");
    let artist = links(&p, "artists").into_iter().find(|l| l.0 == "The Weeknd").expect("The Weeknd").1;
    click(&ctx, &mut p, artist.center());
    assert_eq!(p.page, Page::Group("artists", "The Weeknd".into()));

    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
