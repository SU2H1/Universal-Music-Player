//! 2.6 item 1am in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: Add to Mood in a song's menu puts the song into a
//! mood, Remove from this mood on a mood's page takes it out, Back to the Analysis forgets
//! the choice, the songs that sound like a chosen one follow it (`moods::with_choices()`),
//! and Details, the Moods page and player.json show it.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::moods::{self, Mood};
use realhires::settings::Settings;
use realhires::{musiclib, playerstate};
use std::collections::HashMap;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};
use realhires::tr;

const W: f32 = 1024.0;
const H: f32 = 768.0;

fn song(dir: &std::path::Path, n: usize, title: &str) -> String {
    let d = dir.join("Evening");
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=4", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Lantern".into(), "album=Evening".into(), format!("track={}", n + 1)];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// What the analysis found for a song of `bpm`, loudness `energy` dB, key and brightness.
fn analysed(bpm: i64, energy: f64, mode: &str, brightness: f64) -> Mood {
    let tempo = moods::tempo_label(bpm).to_string();
    let energy_label = moods::energy_label(energy).to_string();
    let mood = moods::mood_label(mode, 1.0, brightness, &tempo, &energy_label).to_string();
    Mood { bpm, energy, brightness, key: "A".into(), mode: mode.into(), key_strength: 1.0, tempo, energy_label, mood, seconds: 90.0, ..Default::default() }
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

fn press(ctx: &egui::Context, p: &mut Player, at: Pos2, button: PointerButton) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button, pressed: false, modifiers: Default::default() }]);
}

fn last(texts: &[(String, Rect)], text: &str) -> Pos2 {
    let found = texts.iter().rev().find(|(t, _)| t == text).map(|(_, r)| r.center());
    found.unwrap_or_else(|| panic!("no {text:?} in {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()))
}

/// The titles of the songs the page lists (in the song table, right of the sidebar).
fn listed(ctx: &egui::Context, p: &mut Player, titles: &[&str]) -> Vec<String> {
    let t = settle(ctx, p);
    titles.iter().filter(|x| t.iter().any(|(s, r)| s == *x && r.left() > 200.0)).map(|x| x.to_string()).collect()
}

/// Right-clicks the song `title` on the page and clicks `item` in its menu, or `item` in
/// the submenu `sub` (the pointer goes along the submenu's row first).
fn menu_item(ctx: &egui::Context, p: &mut Player, title: &str, sub: Option<&str>, item: &str) {
    let t = settle(ctx, p);
    let row = t.iter().rev().find(|(s, r)| s == title && r.left() > 200.0).map(|(_, r)| r.center()).expect("the song's row");
    press(ctx, p, row, PointerButton::Secondary);
    let mut t = settle(ctx, p);
    if let Some(sub) = sub {
        let at = last(&t, sub);
        run(ctx, p, vec![Event::PointerMoved(at)]);
        t = settle(ctx, p);
        let to = last(&t, item);
        run(ctx, p, vec![Event::PointerMoved(pos2(to.x, at.y))]);
        t = settle(ctx, p);
    }
    let at = last(&t, item);
    press(ctx, p, at, PointerButton::Primary);
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
    settle(ctx, p);
}

#[test]
fn moods_26_add_remove_and_learn() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-moods26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let titles = ["Dusk", "Ember", "Rush"];
    let paths: Vec<String> = titles.iter().enumerate().map(|(i, t)| song(&music, i, t)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == 3 && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
    // what the analysis found: Dusk and Ember slow, quiet and minor (Sad), Rush fast and loud (Intense)
    let mut found = HashMap::new();
    found.insert(paths[0].clone(), analysed(80, -22.0, "minor", 1200.0));
    found.insert(paths[1].clone(), analysed(82, -21.5, "minor", 1250.0));
    found.insert(paths[2].clone(), analysed(150, -8.0, "minor", 3000.0));
    p.moods.analysed = Arc::new(found);
    p.moods_changed();
    p.go(Page::Mood("mood", "Sad".into()));
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk", "Ember"]);

    // ---- Add to Mood → Chill for Dusk: Dusk is the user's Chill, Ember (just like it) follows
    menu_item(&ctx, &mut p, "Dusk", Some("Add to Mood"), "Chill");
    assert_eq!(p.state.song_mood_of(&paths[0]), "Chill");
    assert_eq!((p.moods.map[&paths[0]].mood.as_str(), p.moods.map[&paths[0]].by), ("Chill", moods::BY_YOU));
    assert_eq!((p.moods.map[&paths[1]].mood.as_str(), p.moods.map[&paths[1]].by), ("Chill", moods::BY_LEARNING));
    assert_eq!(p.moods.map[&paths[2]].mood, "Intense", "nothing like it");
    assert!(listed(&ctx, &mut p, &titles).is_empty(), "the Sad page follows at once");
    assert!(settle(&ctx, &mut p).iter().any(|(t, _)| t == "No song has this label yet. Songs get their labels while they are analysed."));
    p.go(Page::Mood("mood", "Chill".into()));
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk", "Ember"]);
    let texts: Vec<String> = settle(&ctx, &mut p).into_iter().map(|t| t.0).collect();
    assert!(texts.iter().any(|t| t.starts_with("Put a song into this mood with Add to Mood")), "{texts:?}");
    // Details and the tooltip say whose mood it is
    let rows = crate::moodpages::detail_rows(p.moods.map.get(&paths[0]));
    assert_eq!(rows[0].1, "Chill, Calm (your choice)");
    let rows = crate::moodpages::detail_rows(p.moods.map.get(&paths[1]));
    assert_eq!(rows[0].1, "Chill, Calm (learned from your choices)");
    assert!(crate::moodpages::mood_tip(&paths[1]).starts_with("Learned from your choices: Chill"));

    // ---- Remove from this mood for Ember: it leaves Chill and goes back to what the analysis says
    menu_item(&ctx, &mut p, "Ember", None, "Remove from this mood");
    assert_eq!(p.state.song_mood_of(&paths[1]), "not:Chill");
    assert_eq!(p.moods.map[&paths[1]].mood, "Sad");
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk"]);
    // the Moods page says what the analysis learns from
    p.go(Page::Moods);
    let texts: Vec<String> = settle(&ctx, &mut p).into_iter().map(|t| t.0).collect();
    assert!(texts.iter().any(|t| t.ends_with("It learns from your choices for 2 songs.")), "{texts:?}");
    // kept in player.json
    let saved = playerstate::load(None);
    assert_eq!((saved.song_mood_of(&paths[0]), saved.song_mood_of(&paths[1])), ("Chill", "not:Chill"));

    // ---- taken out of the mood the analysis gave: in no mood
    p.go(Page::Mood("mood", "Intense".into()));
    menu_item(&ctx, &mut p, "Rush", None, "Remove from this mood");
    assert_eq!((p.moods.map[&paths[2]].mood.as_str(), p.moods.map[&paths[2]].by), ("", moods::BY_YOU));
    assert_eq!(crate::moodpages::detail_rows(p.moods.map.get(&paths[2]))[0].1, "In no mood: you took it out of its mood.");
    assert!(listed(&ctx, &mut p, &titles).is_empty());

    // ---- Back to the Analysis: the choice is forgotten
    p.go(Page::Mood("mood", "Chill".into()));
    menu_item(&ctx, &mut p, "Dusk", Some("Add to Mood"), "Back to the Analysis");
    assert_eq!(p.state.song_mood_of(&paths[0]), "");
    assert_eq!((p.moods.map[&paths[0]].mood.as_str(), p.moods.map[&paths[0]].by), ("Sad", moods::BY_ANALYSIS));
    assert!(listed(&ctx, &mut p, &titles).is_empty());

    // several songs at once: the same choice for all of them
    p.set_song_mood(&paths, "Happy");
    assert!(paths.iter().all(|x| p.moods.map[x].mood == "Happy" && p.moods.map[x].by == moods::BY_YOU));
    p.set_song_mood(&paths, "");
    assert!(p.state.song_moods.is_empty() && *p.moods.map == *p.moods.analysed);

    // in Japanese
    realhires::i18n::set_thread_language("ja");
    assert_ne!(tr!("Add to Mood"), "Add to Mood");
    assert_ne!(tr!("Remove from this mood"), "Remove from this mood");
    realhires::i18n::set_thread_language("");

    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
