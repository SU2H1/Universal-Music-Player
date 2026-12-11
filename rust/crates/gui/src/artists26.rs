//! 2.6 items 1ad and 1ae in the egui player (the tests; Rust app only), headlessly in a
//! 1024 x 768 window like the CI runners' screens.
//!
//! 1ad: "Tyler, the Creator" is one artist, also in a field that names another artist of
//! the library ("Tyler, the Creator & Kali Uchis") and when "Tyler" is an artist of its own.
//! 1ae: Settings → Library → Artist names that are never split: a name typed there is kept
//! whole, and the library is grouped again at once (no update of the library).

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// The songs: (title, artist).
const SONGS: [(&str, &str); 5] = [
    ("Earfquake", "Tyler, the Creator"),
    ("See You Again", "Tyler, the Creator & Kali Uchis"),
    ("After the Storm", "Kali Uchis"),
    ("Small Town", "Tyler"),
    ("Young Folks", "Peter, Bjorn & John x Tyler"),
];

fn song(dir: &std::path::Path, n: usize, (title, artist): (&str, &str)) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=5", 300 + 40 * n);
    let meta = [format!("title={title}"), format!("artist={artist}"), "album=Mix".to_string(), format!("track={}", n + 1)];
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

/// A few frames (pages settle), then the texts drawn.
fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..5 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
}

/// A click: the press and the release in separate frames.
fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(at, true)]);
    run(ctx, p, vec![button(at, false)]);
}

/// The artists of the Artists page.
fn artists(p: &Player) -> Vec<String> {
    p.lib.groups("artists").iter().map(|g| g.name.clone()).collect()
}

/// Scrolls the Settings page until `text` shows on the screen; where it is.
fn scroll_to(ctx: &egui::Context, p: &mut Player, text: &str) -> Rect {
    for _ in 0..40 {
        let texts = settle(ctx, p);
        if let Some((_, r)) = texts.iter().find(|(t, r)| t == text && r.bottom() < H - 120.0 && r.top() > 60.0) {
            return *r;
        }
        run(ctx, p, vec![Event::PointerMoved(pos2(600.0, 400.0))]);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        };
        run(ctx, p, vec![wheel]);
        for _ in 0..20 {
            run(ctx, p, vec![]);
        }
    }
    panic!("{text:?} never showed on the Settings page");
}

#[test]
fn artists_26_whole_names_and_the_never_split_list() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-artists26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let paths: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }

    // 1ad: one "Tyler, the Creator", beside Tyler and Kali Uchis; "Peter, Bjorn & John x
    // Tyler" is split at every separator, since the name is in no list yet
    let names = artists(&p);
    for want in ["Tyler, the Creator", "Kali Uchis", "Tyler", "Peter", "Bjorn", "John"] {
        assert!(names.iter().any(|n| n == want), "{want:?} in {names:?}");
    }
    assert!(!names.iter().any(|n| n == "the Creator"), "{names:?}");
    let duet = p.lib.track(&paths[1]).unwrap().clone();
    assert_eq!(p.lib.artists_of(&duet), ["Tyler, the Creator", "Kali Uchis"]);
    // the artist's page lists the duet once
    p.go(Page::Group("artists", "Tyler, the Creator".into()));
    let texts = settle(&ctx, &mut p);
    assert!(texts.iter().any(|(t, _)| t == "Tyler, the Creator"));

    // 1ae: the name typed under Settings → Library is kept whole, the library grouped at once
    p.settings_group = crate::pages::settings_tab_of("Library");
    p.go(Page::Settings);
    let label = scroll_to(&ctx, &mut p, "Artist names that are never split");
    let texts = settle(&ctx, &mut p);
    assert!(texts.iter().any(|(t, _)| t == "No name yet."));
    let field = texts
        .iter()
        .find(|(t, r)| t == "Artist name" && (r.center().y - label.center().y).abs() < 80.0)
        .map(|(_, r)| *r)
        .expect("the field to type a name");
    click(&ctx, &mut p, field.center());
    run(&ctx, &mut p, vec![Event::Text("Peter,  Bjorn & John".into())]);
    run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Enter, physical_key: None, pressed: false, repeat: false, modifiers: Default::default() }]);
    let gen = p.lib.gen;
    let t0 = Instant::now();
    while p.lib.gen == gen {
        assert!(t0.elapsed() < Duration::from_secs(10), "the settings were not applied");
        run(&ctx, &mut p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(p.scanner.cfg.artist_whole_names, ["Peter, Bjorn & John"]);
    assert_eq!(realhires::settings::load(None).artist_whole_names, ["Peter, Bjorn & John"]);
    assert!(!p.library_updating(), "grouped again without reading the files");
    let names = artists(&p);
    assert!(names.iter().any(|n| n == "Peter, Bjorn & John") && !names.iter().any(|n| n == "Bjorn"), "{names:?}");
    let texts = settle(&ctx, &mut p);
    let row = texts
        .iter()
        .find(|(t, r)| t == "Peter, Bjorn & John" && (r.center().y - label.center().y).abs() < 80.0)
        .map(|(_, r)| *r)
        .expect("the name listed in the box");
    // 2.28: a list box of a fixed height: the label stays where it was, Remove waits for a
    // name to be chosen
    let label_now = texts.iter().find(|(t, _)| t == "Artist names that are never split").map(|(_, r)| *r).unwrap();
    assert!((label_now.center().y - label.center().y).abs() < 1.0, "the label did not move: {label:?} {label_now:?}");
    let before = p.lib.gen;
    let remove_at = |texts: &[(String, egui::Rect)]| {
        texts
            .iter()
            .filter(|(t, r)| t == "Remove" && (r.center().y - label.center().y).abs() < 100.0)
            .map(|(_, r)| *r)
            .next()
            .expect("the Remove button")
    };
    click(&ctx, &mut p, remove_at(&texts).center());
    settle(&ctx, &mut p);
    assert_eq!(p.scanner.cfg.artist_whole_names, ["Peter, Bjorn & John"], "nothing chosen, nothing removed");
    assert_eq!(p.lib.gen, before);
    click(&ctx, &mut p, row.center());
    let texts = settle(&ctx, &mut p);

    // removed again: split as before
    let remove = texts
        .iter()
        .filter(|(t, r)| t == "Remove" && (r.center().y - label.center().y).abs() < 100.0)
        .map(|(_, r)| *r)
        .next()
        .expect("its Remove button");
    click(&ctx, &mut p, remove.center());
    let gen = p.lib.gen;
    let t0 = Instant::now();
    while p.lib.gen == gen {
        assert!(t0.elapsed() < Duration::from_secs(10), "the settings were not applied");
        run(&ctx, &mut p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(p.scanner.cfg.artist_whole_names.is_empty());
    assert!(artists(&p).iter().any(|n| n == "Bjorn"));

    drop(p);
    musiclib::set_whole_artist_names(&[]);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.6.1 item 1bc: Settings → Library → Genre names that are never split, as artist names
/// are: a genre typed there is kept whole, and the library is grouped again at once.
#[test]
fn genres_26_the_never_split_list() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-genres26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    // (title, genre): "Funk" and "Soul" are genres of their own, so "Funk & Soul" is cut
    for (n, (title, genre)) in [("Groove", "Funk"), ("Heart", "Soul"), ("Both", "Funk & Soul")].iter().enumerate() {
        let out = music.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=8000:duration=5", 300 + 40 * n);
        let meta = [format!("title={title}"), "artist=Band".to_string(), "album=Mix".to_string(), format!("genre={genre}")];
        let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
        for m in &meta {
            args.extend(["-metadata", m.as_str()]);
        }
        args.push(&out);
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    }
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == 3 && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    let genres = |p: &Player| p.lib.groups("genres").iter().map(|g| g.name.clone()).collect::<Vec<_>>();
    assert_eq!(genres(&p), ["Funk", "Soul"]);
    // the name typed under Settings → Library is kept whole, the library grouped at once
    p.settings_group = crate::pages::settings_tab_of("Library");
    p.go(Page::Settings);
    let label = scroll_to(&ctx, &mut p, "Genre names that are never split");
    let texts = settle(&ctx, &mut p);
    let field = texts
        .iter()
        .find(|(t, r)| t == "Genre name" && (r.center().y - label.center().y).abs() < 80.0)
        .map(|(_, r)| *r)
        .expect("the field to type a genre");
    click(&ctx, &mut p, field.center());
    run(&ctx, &mut p, vec![Event::Text("funk  & soul".into())]);
    run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Enter, physical_key: None, pressed: false, repeat: false, modifiers: Default::default() }]);
    let gen = p.lib.gen;
    let t0 = Instant::now();
    while p.lib.gen == gen {
        assert!(t0.elapsed() < Duration::from_secs(10), "the settings were not applied");
        run(&ctx, &mut p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(p.scanner.cfg.genre_whole_names, ["funk & soul"]);
    assert_eq!(realhires::settings::load(None).genre_whole_names, ["funk & soul"]);
    assert!(p.scanner.cfg.artist_whole_names.is_empty(), "the artists' list is another one");
    assert!(!p.library_updating(), "grouped again without reading the files");
    assert_eq!(genres(&p), ["Funk", "Funk & Soul", "Soul"]);
    // Japanese
    i18n::set_thread_language("日本語");
    assert_ne!(realhires::tr!("Genre names that are never split"), "Genre names that are never split");
    i18n::set_thread_language("en");
    drop(p);
    musiclib::set_whole_genre_names(&[]);
    let _ = std::fs::remove_dir_all(&tmp);
}
