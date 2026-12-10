//! 2.23 (issue #13 item 25): shuffle that stays in one mood (the test; Rust app only),
//! headlessly in a 1024 x 768 window like the CI runners' screens: when the song shuffle goes
//! on from has two or more moods, the shuffle button's menu offers each of them alone ("Only
//! Sad"), and the one picked keeps the songs to come to that mood, with or without the Mood
//! option of Settings → Playback; a click on it again goes back; a song with one mood offers
//! nothing new (the Mood option is the choice, as before); the entries wait while shuffle is
//! off; a new list played, or shuffle turned off, starts without it.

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

/// A four-second song `title`.
fn song(dir: &std::path::Path, n: usize, title: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=4", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Lantern".to_string(), format!("album={title} (Single)"), "genre=Pop".to_string()];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// A song in `moods` (the first the analysis's own, the others added).
fn analysed(moods: &[&str]) -> Mood {
    Mood {
        bpm: 100,
        energy: -14.0,
        key: "A".into(),
        mode: "major".into(),
        mood: moods.first().copied().unwrap_or_default().into(),
        also: moods.iter().skip(1).map(|m| m.to_string()).collect(),
        seconds: 4.0,
        ..Default::default()
    }
}

fn isolate(tmp: &std::path::Path) {
    let _ = std::fs::remove_dir_all(tmp);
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
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
}

type Texts = Vec<(String, Rect)>;

/// One frame: the texts drawn and where.
fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Texts {
    fn walk(shape: &egui::Shape, out: &mut Texts) {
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

fn settle(ctx: &egui::Context, p: &mut Player) -> Texts {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) -> Texts {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
    settle(ctx, p)
}

/// The shuffle button's menu, opened.
fn menu(ctx: &egui::Context, p: &mut Player) -> Texts {
    settle(ctx, p);
    assert!(p.shuffle_button.is_positive(), "the shuffle button is drawn");
    let button = p.shuffle_button.center();
    let t = click(ctx, p, button);
    assert!(t.iter().any(|(s, _)| s == "Same album"), "the shuffle menu opened");
    t
}

/// Esc: closes the menu.
fn esc(ctx: &egui::Context, p: &mut Player) -> Texts {
    let key = |pressed| Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
    run(ctx, p, vec![key(true)]);
    run(ctx, p, vec![key(false)]);
    let t = settle(ctx, p);
    assert!(!t.iter().any(|(s, _)| s == "Same album"), "Esc closed the menu");
    t
}

fn shows(t: &Texts, text: &str) -> bool {
    t.iter().any(|(s, _)| s == text)
}

fn at(t: &Texts, text: &str) -> Pos2 {
    t.iter().find(|(s, _)| s == text).map(|(_, r)| r.center()).unwrap_or_else(|| panic!("{text:?} is not shown"))
}

#[test]
fn shuffle_223_keeps_to_one_mood() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-mood223-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    // (title, moods)
    let songs: [(&str, &[&str]); 6] =
        [("Harbour", &["Sad", "Calm"]), ("Tide", &["Sad"]), ("Gull", &["Calm"]), ("Pier", &["Sad", "Calm"]), ("Sail", &["Happy"]), ("Fog", &[])];
    let paths: Vec<String> = songs.iter().enumerate().map(|(i, s)| song(&music, i, s.0)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == songs.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
    let found: HashMap<String, Mood> = paths.iter().zip(&songs).map(|(path, s)| (path.clone(), analysed(s.1))).collect();
    p.moods.analysed = Arc::new(found);
    p.moods_changed();
    let path = |title: &str| paths[songs.iter().position(|s| s.0 == title).unwrap()].clone();
    let titles = |p: &Player| -> Vec<String> {
        let mut v: Vec<String> = p.queue.as_ref().unwrap().up_next(20).iter().map(|x| songs[paths.iter().position(|q| q == x).unwrap()].0.to_string()).collect();
        v.sort();
        v
    };

    // ---- shuffle all songs from Harbour (Sad and Calm): both alone in the menu
    p.set_shuffle("library");
    p.play_list(paths.clone(), Some(&path("Harbour")), "Library");
    assert_eq!(titles(&p).len(), 5, "nothing picked: every other song");
    assert_eq!(p.shuffle_mood_choices(), ["Sad", "Calm"]);
    let t = menu(&ctx, &mut p);
    for s in ["Keep to one mood", "Only Sad", "Only Calm"] {
        assert!(shows(&t, s), "{s:?} in the shuffle menu");
    }
    assert!(at(&t, "Only Sad").y > at(&t, "Same album").y, "after the shuffle modes");
    // Only Sad: the Sad songs alone, without the Mood option ticked
    assert!(p.state.shuffle_keep.is_empty());
    let t = click(&ctx, &mut p, at(&t, "Only Sad"));
    assert!(!shows(&t, "Same album"), "the menu closed");
    assert_eq!(p.shuffle_mood_only(), Some("Sad"));
    assert_eq!(titles(&p), ["Pier", "Tide"]);
    // Only Calm instead
    let t = menu(&ctx, &mut p);
    let t = click(&ctx, &mut p, at(&t, "Only Calm"));
    assert!(!shows(&t, "Same album"));
    assert_eq!(titles(&p), ["Gull", "Pier"]);
    // the Mood option ticked too: still Calm alone (any of its moods was Sad or Calm)
    p.set_shuffle_keep("mood", true);
    assert_eq!(titles(&p), ["Gull", "Pier"]);
    // a click on the one picked goes back: the Mood option's any of its moods
    let t = menu(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "Only Calm"));
    assert_eq!(p.shuffle_mood_only(), None);
    assert_eq!(titles(&p), ["Gull", "Pier", "Tide"]);
    p.set_shuffle_keep("mood", false);

    // ---- it goes on with the next songs, and stays in the menu to be turned off
    let t = menu(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "Only Sad"));
    p.next();
    settle(&ctx, &mut p);
    let now = p.queue.as_ref().unwrap().current().unwrap().to_string();
    assert!(now == path("Tide") || now == path("Pier"), "a Sad song plays next");
    assert!(titles(&p).iter().all(|t| t == "Tide" || t == "Pier"), "{:?}", titles(&p));
    if now == path("Tide") {
        assert!(p.shuffle_mood_choices().is_empty(), "Tide has one mood");
        let t = menu(&ctx, &mut p);
        assert!(shows(&t, "Only Sad") && !shows(&t, "Only Calm"), "the one picked stays offered");
        esc(&ctx, &mut p);
    }

    // ---- a new list played starts without it
    p.play_list(paths.clone(), Some(&path("Pier")), "Library");
    assert_eq!(p.shuffle_mood_only(), None);
    assert_eq!(titles(&p).len(), 5);

    // ---- a song with one mood: nothing new (the Mood option is the choice, as before)
    p.play_list(paths.clone(), Some(&path("Sail")), "Library");
    assert!(p.shuffle_mood_choices().is_empty());
    let t = menu(&ctx, &mut p);
    assert!(!shows(&t, "Keep to one mood"), "one mood: no entries");
    esc(&ctx, &mut p);
    p.play_list(paths.clone(), Some(&path("Fog")), "Library");
    assert!(p.shuffle_mood_choices().is_empty(), "no mood yet: nothing");

    // ---- shuffle off: the entries wait (greyed out), and turning shuffle off forgets a pick
    p.play_list(paths.clone(), Some(&path("Harbour")), "Library");
    p.set_shuffle_mood(Some("Sad"));
    p.set_shuffle("off");
    assert_eq!(p.shuffle_mood_only(), None);
    let t = menu(&ctx, &mut p);
    assert!(shows(&t, "Only Sad"));
    click(&ctx, &mut p, at(&t, "Only Sad"));
    assert_eq!(p.shuffle_mood_only(), None, "greyed out while shuffle is off");

    // ---- in Japanese too
    esc(&ctx, &mut p);
    p.set_shuffle("library");
    realhires::i18n::set_thread_language("ja");
    settle(&ctx, &mut p);
    let button = p.shuffle_button.center();
    let t = click(&ctx, &mut p, button);
    let heading = realhires::i18n::tr("Keep to one mood");
    assert_ne!(heading, "Keep to one mood", "a Japanese text");
    assert!(shows(&t, heading) && !shows(&t, "Keep to one mood") && !shows(&t, "Only Sad"), "translated");
    realhires::i18n::set_thread_language("en");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
