//! 2.6 items 1ag, 1ah and 1ai in the egui player (the tests; Rust app only), headlessly in
//! a 1024 x 768 window like the CI runners' screens.
//!
//! 1ah: a genre field separated by commas ("Country Pop, Dance, …") is split into its
//! genres, each its own link on the album page and its own card on the Genres page.
//! 1ag: a long page title ends before the page's Play, Shuffle and "…" buttons.
//! 1ai: a new song's lyrics start at the top instead of keeping the last song's scroll.

use egui::{pos2, vec2, Event, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{NpTab, Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// The user's field of 2026-12-04 (1ah).
const FIELD: &str = "Country Pop, Dance, Dance-Pop, Electro House, Electronic, Electropop, Folk Pop, House, Pop, Progressive House";

/// A long genre (1ag): one genre, so the page is named after all of it.
const LONG: &str = "Progressive Electro House Country Pop Dance Pop Electropop Folk Pop Progressive House Deluxe Collection";

/// The songs: (title, album, genre).
const SONGS: [(&str, &str, &str); 3] = [("Lights", "Neon", FIELD), ("Harbor", "Neon", FIELD), ("Lantern", "Longest", LONG)];

fn song(dir: &std::path::Path, n: usize, (title, album, genre): (&str, &str, &str)) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=120", 300 + 40 * n);
    let meta = [
        format!("title={title}"),
        format!("artist={album} Band"),
        format!("album={album}"),
        format!("track={}", n + 1),
        format!("genre={genre}"),
    ];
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

/// A few frames (pages and grids settle), then the texts drawn.
fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..5 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn has(texts: &[(String, Rect)], s: &str) -> bool {
    texts.iter().any(|(t, _)| t == s)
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
    for _ in 0..30 {
        run(ctx, p, vec![]);
    }
}

/// Where a lyrics line `text` was drawn on Now Playing, if it was.
fn line_at(texts: &[(String, Rect)], text: &str) -> Option<Rect> {
    texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
}

/// Where the plain lyrics (one text starting with "Plain line 0") were drawn.
fn plain_at(texts: &[(String, Rect)]) -> Option<Rect> {
    texts.iter().find(|(t, _)| t.starts_with("Plain line 0\n")).map(|(_, r)| *r)
}

#[test]
fn fixes_26_comma_genres_long_titles_and_lyrics_from_the_top() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-fixes26-{}", std::process::id()));
    isolate(&tmp);
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    let ctx = egui::Context::default();
    let (mut p, paths) = player(&ctx, &tmp);

    // 1ah: the Genres page has a card per genre of the field, not the whole field
    let genres: Vec<String> = p.lib.groups("genres").iter().map(|g| g.name.clone()).collect();
    for g in FIELD.split(", ") {
        assert!(genres.iter().any(|n| n == g), "{g:?} in {genres:?}");
    }
    assert!(!genres.iter().any(|n| n == FIELD), "{genres:?}");
    // … and the album page's line has a link per genre
    let neon = p.lib.albums.iter().find(|a| a.title == "Neon").unwrap().key.clone();
    p.go(Page::Album(neon));
    let texts = settle(&ctx, &mut p);
    for g in ["Country Pop", "Dance-Pop", "Progressive House"] {
        assert!(has(&texts, g), "the link {g:?} on the album page");
    }

    // 1ag: a genre page with a long name: the title ends before Play, cut with "…"
    p.go(Page::Group("genres", LONG.into()));
    settle(&ctx, &mut p);
    let title = p.group_title_rect.expect("the title");
    let play = p.group_play_rect.expect("the Play button");
    assert!(title.right() <= play.left(), "the title {title:?} runs under Play {play:?}");
    assert!(play.right() <= W, "Play stays on the screen: {play:?}");
    // a short name is drawn whole
    p.go(Page::Group("genres", "Dance".into()));
    let texts = settle(&ctx, &mut p);
    assert!(has(&texts, "Dance"));

    // 1ai: lyrics start at the top for a new song (plain lyrics, then synced ones)
    let plain: Vec<String> = (0..120).map(|i| format!("Plain line {i}")).collect();
    std::fs::write(realhires::lyrics::sidecar(&paths[0], ".txt"), plain.join("\n") + "\n").unwrap();
    std::fs::write(realhires::lyrics::sidecar(&paths[1], ".txt"), plain.join("\n") + "\n").unwrap();
    p.play_list(vec![paths[0].clone(), paths[1].clone()], Some(&paths[0]), "Neon");
    p.toggle_play(); // paused
    p.go(Page::NowPlaying);
    p.np_tab = NpTab::Lyrics;
    let texts = settle(&ctx, &mut p);
    let lrect = p.np_hits.lyrics_rect.expect("the lyrics");
    let top = plain_at(&texts).expect("the plain lyrics").top();
    assert!((top - lrect.top()).abs() < 20.0, "starts at the top: {top} {lrect:?}");
    wheel(&ctx, &mut p, lrect.center(), -6000.0);
    let texts = settle(&ctx, &mut p);
    let scrolled = plain_at(&texts).expect("the plain lyrics").top();
    assert!(scrolled < lrect.top() - 500.0, "scrolled down: {scrolled}");
    // the page left and opened again keeps the song's place
    p.go(Page::Albums);
    settle(&ctx, &mut p);
    p.go(Page::NowPlaying);
    p.np_tab = NpTab::Lyrics;
    let texts = settle(&ctx, &mut p);
    let again = plain_at(&texts).expect("the plain lyrics").top();
    assert!((again - scrolled).abs() < 2.0, "kept within one song: {again} {scrolled}");
    // the next song: from the top
    p.next();
    let t0 = Instant::now();
    while p.now.as_ref().map(|n| n.path.as_str()) != Some(paths[1].as_str()) {
        assert!(t0.elapsed() < Duration::from_secs(20), "the next song");
        run(&ctx, &mut p, vec![]);
    }
    let texts = settle(&ctx, &mut p);
    let next = plain_at(&texts).expect("the next song's lyrics").top();
    assert!((next - lrect.top()).abs() < 20.0, "the next song starts at the top: {next} {lrect:?}");

    // synced: scrolled away on one song, the next one follows its current line from the start
    let synced: Vec<String> = (0..120).map(|i| format!("[{:02}:{:02}.00]Synced line {i}", i / 60, i % 60)).collect();
    std::fs::write(realhires::lyrics::sidecar(&paths[2], ".lrc"), synced.join("\n") + "\n").unwrap();
    std::fs::write(realhires::lyrics::sidecar(&paths[0], ".lrc"), synced.join("\n") + "\n").unwrap();
    p.play_list(vec![paths[2].clone(), paths[0].clone()], Some(&paths[2]), "Mix");
    p.toggle_play();
    p.go(Page::NowPlaying);
    p.np_tab = NpTab::Lyrics;
    settle(&ctx, &mut p);
    let lrect = p.np_hits.lyrics_rect.expect("the lyrics");
    wheel(&ctx, &mut p, lrect.center(), -6000.0);
    assert!(p.lyrics_away, "scrolled away from the current line");
    let texts = settle(&ctx, &mut p);
    assert!(line_at(&texts, "Synced line 0").is_none_or(|r| r.bottom() < lrect.top()), "line 0 scrolled out");
    p.next();
    let t0 = Instant::now();
    while p.now.as_ref().map(|n| n.path.as_str()) != Some(paths[0].as_str()) {
        assert!(t0.elapsed() < Duration::from_secs(20), "the next song");
        run(&ctx, &mut p, vec![]);
    }
    let texts = settle(&ctx, &mut p);
    assert!(!p.lyrics_away, "following again");
    let first = line_at(&texts, "Synced line 0").expect("the first line is shown");
    assert!(lrect.contains_rect(first), "the first line in view: {first:?} {lrect:?}");

    drop(p);
    std::env::remove_var("REALHIRES_NO_ANIMATION");
    let _ = std::fs::remove_dir_all(&tmp);
}
