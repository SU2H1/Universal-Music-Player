//! 2.6 item 1ar in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: Settings → Playback's last rows (where the user chose
//! to have them on 2026-12-07; 2.6.0 had them in the shuffle button's menu) are "Shuffle: keep
//! to the same" Mood, Genre, Artist and Era (decade), and "Shuffle: no repeats within" N songs;
//! ticking them changes the songs to come at once, every option ticked must hold, Restore the
//! defaults of this group clears them, and player.json keeps them for the next start.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::moods::Mood;
use realhires::settings::Settings;
use realhires::{musiclib, playerstate};
use std::collections::HashMap;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::player::Player;

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// A four-second song `title` by `artist` in `genre` from `year`.
fn song(dir: &std::path::Path, n: usize, title: &str, artist: &str, genre: &str, year: &str) -> String {
    let d = dir.join(artist);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=4", 300 + 40 * n);
    let meta = [
        format!("title={title}"),
        format!("artist={artist}"),
        format!("album={title} (Single)"),
        format!("genre={genre}"),
        format!("date={year}"),
        "track=1".to_string(),
    ];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

fn analysed(mood: &str) -> Mood {
    Mood { bpm: 100, energy: -14.0, key: "A".into(), mode: "major".into(), mood: mood.into(), seconds: 4.0, ..Default::default() }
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

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
    settle(ctx, p);
}

/// Scrolls the Settings page until `text` shows (away from the page's top and bottom).
fn scroll_to(ctx: &egui::Context, p: &mut Player, text: &str) -> Rect {
    for _ in 0..40 {
        let texts = settle(ctx, p);
        if let Some((_, r)) = texts.iter().find(|(t, r)| t == text && r.bottom() < H - 10.0 && r.top() > 60.0) {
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
    let texts = settle(ctx, p);
    let near: Vec<_> = texts.iter().filter(|(t, _)| t.contains(&text[..text.len().min(12)])).collect();
    panic!("{text:?} never showed on the Settings page: {near:?}");
}

/// Clicks `text` on the settings row `row` (right of its label).
fn tick(ctx: &egui::Context, p: &mut Player, row: &str, text: &str) {
    let h = scroll_to(ctx, p, row);
    let t = settle(ctx, p);
    let at = t
        .iter()
        .find(|(s, r)| s == text && r.left() > h.right() && (r.center().y - h.center().y).abs() < 12.0)
        .map(|(_, r)| r.center())
        .unwrap_or_else(|| panic!("no {text:?} on the row {row:?}"));
    click(ctx, p, at);
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

#[test]
fn shuffle_26_keeps_to_mood_genre_artist_era_and_spaces_repeats() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-shuffle26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    // (title, artist, genre, year, mood)
    let songs = [
        ("Harbour", "Lantern", "Rock", "1994", "Sad"),
        ("Tide", "Lantern", "Rock", "1997-03-01", "Sad"),
        ("Gull", "Lantern", "Jazz", "1995", "Sad"),
        ("Pier", "Beacon", "Rock", "1996", "Sad"),
        ("Mast", "Lantern", "Rock", "2008", "Sad"),
        ("Sail", "Lantern", "Rock", "1993", "Happy"),
        ("Fog", "Beacon", "Jazz", "2011", "Happy"),
    ];
    let paths: Vec<String> = songs.iter().enumerate().map(|(i, s)| song(&music, i, s.0, s.1, s.2, s.3)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg.clone(), vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == songs.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
    let found: HashMap<String, Mood> = paths.iter().zip(&songs).map(|(path, s)| (path.clone(), analysed(s.4))).collect();
    p.moods.analysed = Arc::new(found);
    p.moods_changed();
    let path = |title: &str| paths[songs.iter().position(|s| s.0 == title).unwrap()].clone();
    let titles = |v: Vec<String>| -> Vec<String> {
        sorted(v.iter().map(|x| songs[paths.iter().position(|q| q == x).unwrap()].0.to_string()).collect())
    };

    // shuffle all songs, starting from Harbour (Sad, Rock, by Lantern, 1990s)
    p.set_shuffle("library");
    p.play_list(paths.clone(), Some(&path("Harbour")), "Library");
    let next = |p: &Player| titles(p.queue.as_ref().unwrap().up_next(20));
    assert_eq!(next(&p).len(), 6, "no option: every other song");

    // ---- Settings → Playback: the Shuffle part
    p.settings_group = realhires::settings::GROUPS.iter().position(|g| *g == "Playback").unwrap();
    p.go(crate::player::Page::Settings);
    scroll_to(&ctx, &mut p, "Shuffle: keep to the same");
    let t = settle(&ctx, &mut p);
    for s in ["Mood", "Genre", "Artist", "Era (decade)", "Shuffle: no repeats within", "10 songs", "100 songs"] {
        assert!(t.iter().any(|(x, _)| x == s), "{s:?} in Settings → Playback");
    }
    // Mood: the other Sad songs
    tick(&ctx, &mut p, "Shuffle: keep to the same", "Mood");
    assert_eq!(p.state.shuffle_keep, ["mood"]);
    assert_eq!(p.queue.as_ref().unwrap().keep, ["mood"]);
    assert_eq!(next(&p), ["Gull", "Mast", "Pier", "Tide"]);
    // and Genre: both hold
    tick(&ctx, &mut p, "Shuffle: keep to the same", "Genre");
    assert_eq!(p.state.shuffle_keep, ["mood", "genre"]);
    assert_eq!(next(&p), ["Mast", "Pier", "Tide"]);
    // and Era: the 1990s
    tick(&ctx, &mut p, "Shuffle: keep to the same", "Era (decade)");
    assert_eq!(next(&p), ["Pier", "Tide"]);
    // and Artist: Lantern
    tick(&ctx, &mut p, "Shuffle: keep to the same", "Artist");
    assert_eq!(p.state.shuffle_keep, ["mood", "genre", "artist", "era"]);
    assert_eq!(next(&p), ["Tide"]);
    // Genre off again
    tick(&ctx, &mut p, "Shuffle: keep to the same", "Genre");
    assert_eq!(p.state.shuffle_keep, ["mood", "artist", "era"]);
    assert_eq!(next(&p), ["Gull", "Tide"]);
    // the engine was told the song that follows
    let follows = p.queue.as_ref().unwrap().clone().next(true).expect("a song follows");
    assert!(["Gull", "Tide"].iter().any(|t| path(t) == follows));
    // No repeats within 10 songs
    tick(&ctx, &mut p, "Shuffle: no repeats within", "10 songs");
    assert_eq!((p.state.shuffle_gap, p.queue.as_ref().unwrap().gap), (10, 10));
    // Restore the defaults of this group clears them too
    let restore = scroll_to(&ctx, &mut p, "Restore the defaults of this group");
    click(&ctx, &mut p, restore.center());
    assert!(p.state.shuffle_keep.is_empty() && p.state.shuffle_gap == 0);
    assert!(p.queue.as_ref().unwrap().keep.is_empty() && p.queue.as_ref().unwrap().gap == 0);
    assert_eq!(next(&p).len(), 6);
    tick(&ctx, &mut p, "Shuffle: keep to the same", "Mood");
    tick(&ctx, &mut p, "Shuffle: keep to the same", "Artist");
    tick(&ctx, &mut p, "Shuffle: keep to the same", "Era (decade)");
    tick(&ctx, &mut p, "Shuffle: no repeats within", "10 songs");
    assert_eq!((p.state.shuffle_keep.len(), p.state.shuffle_gap), (3, 10));

    // ---- no repeats: the songs played last come at the end of the order
    p.set_shuffle_keep("mood", false);
    p.set_shuffle_keep("artist", false);
    p.set_shuffle_keep("era", false);
    assert!(p.state.shuffle_keep.is_empty());
    for t in ["Sail", "Fog"] {
        p.play_path(&path(t));
    }
    p.play_list(paths.clone(), Some(&path("Harbour")), "Library");
    let order = p.queue.as_ref().unwrap().up_next(20);
    assert_eq!(order.len(), 6);
    assert_eq!(titles(order[4..].to_vec()), ["Fog", "Sail"], "played within the last 10: last");

    // ---- shuffle off: the list in its order, the options kept for the next time
    p.set_shuffle_keep("mood", true);
    p.set_shuffle("off");
    assert_eq!(p.queue.as_ref().unwrap().up_next(20).len(), 6);
    p.set_shuffle("library");
    assert_eq!(next(&p), ["Gull", "Mast", "Pier", "Tide"]);

    // ---- player.json keeps them, and the next start uses them
    p.save_state();
    let saved = playerstate::load(None);
    assert_eq!((saved.shuffle_keep.clone(), saved.shuffle_gap), (vec!["mood".to_string()], 10));
    drop(p);
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == songs.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!((p.state.shuffle_keep.clone(), p.state.shuffle_gap), (vec!["mood".to_string()], 10));
    let found: HashMap<String, Mood> = paths.iter().zip(&songs).map(|(path, s)| (path.clone(), analysed(s.4))).collect();
    p.moods.analysed = Arc::new(found);
    p.moods_changed();
    p.play_list(paths.clone(), Some(&path("Sail")), "Library");
    assert_eq!(next(&p), ["Fog"], "the other Happy song");

    // in Japanese
    realhires::i18n::set_thread_language("ja");
    for s in ["Shuffle: keep to the same", "Era (decade)", "Shuffle: no repeats within"] {
        assert_ne!(realhires::i18n::tr(s), s, "{s} in Japanese");
    }
    realhires::i18n::set_thread_language("");

    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
