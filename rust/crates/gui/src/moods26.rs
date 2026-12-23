//! 2.6 item 1am in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: Add to Mood in a song's menu puts the song into a
//! mood, Remove from this mood on a mood's page takes it out, Back to the Analysis forgets
//! the choice, the songs that sound like a chosen one follow it (`moods::with_choices()`),
//! and Details, the Moods page and player.json show it.  2.6.1 item 1bd: a song can be in
//! several moods: Add to Mood adds one, the menu ticks every mood the song is in, and a
//! ticked one takes it out.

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

    let moods_of = |p: &Player, i: usize| p.moods.map[&paths[i]].moods().map(str::to_string).collect::<Vec<_>>();
    let sad_chill = vec!["Sad".to_string(), "Chill".to_string()];

    // ---- Add to Mood → Chill for Dusk: Dusk is in Sad (the analysis's) and Chill (2.6.1, 1bd:
    // Add to Mood adds), and Ember, just like it, follows
    menu_item(&ctx, &mut p, "Dusk", Some("Add to Mood"), "Chill");
    // (2.43: and what it was in, or not, is kept with the choice)
    assert_eq!(p.state.song_moods_of(&paths[0]), ["keep:Sad", "keep:not:Happy", "keep:not:Intense", "Chill"]);
    assert_eq!((moods_of(&p, 0), p.moods.map[&paths[0]].by), (sad_chill.clone(), moods::BY_YOU));
    assert_eq!((moods_of(&p, 1), p.moods.map[&paths[1]].by), (sad_chill.clone(), moods::BY_LEARNING));
    assert_eq!(moods_of(&p, 2), ["Intense"], "nothing like it");
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk", "Ember"], "still on the Sad page");
    p.go(Page::Mood("mood", "Chill".into()));
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk", "Ember"]);
    let texts: Vec<String> = settle(&ctx, &mut p).into_iter().map(|t| t.0).collect();
    assert!(texts.iter().any(|t| t.starts_with("Put a song into this mood with Add to Mood")), "{texts:?}");
    // Details, the tooltip and the Mood column name every mood and say whose they are
    let rows = crate::moodpages::detail_rows(p.moods.map.get(&paths[0]));
    assert_eq!(rows[0].1, "Sad, Chill, Calm (your choice)");
    let rows = crate::moodpages::detail_rows(p.moods.map.get(&paths[1]));
    assert_eq!(rows[0].1, "Sad, Chill, Calm (learned from your choices)");
    assert!(crate::moodpages::mood_tip(&paths[1]).starts_with("Learned from your choices: Sad, Chill"));
    assert_eq!(crate::moodpages::cell(&paths[0], true), "Sad, Chill");

    // ---- Remove from this mood for Ember: it leaves Chill and keeps what the analysis says
    menu_item(&ctx, &mut p, "Ember", None, "Remove from this mood");
    assert_eq!(p.state.song_moods_of(&paths[1]), ["keep:Sad", "keep:not:Happy", "keep:not:Intense", "not:Chill"]);
    assert_eq!(moods_of(&p, 1), ["Sad"]);
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk"]);
    // the Moods page says what the analysis learns from
    p.go(Page::Moods);
    let texts: Vec<String> = settle(&ctx, &mut p).into_iter().map(|t| t.0).collect();
    assert!(texts.iter().any(|t| t.ends_with("It learns from your choices for 2 songs.")), "{texts:?}");
    // kept in player.json
    let saved = playerstate::load(None);
    assert_eq!(saved.song_moods, p.state.song_moods);

    // ---- Happy, not ticked, puts Ember into Happy as well
    p.go(Page::Mood("mood", "Sad".into()));
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk", "Ember"]);
    menu_item(&ctx, &mut p, "Ember", Some("Add to Mood"), "Happy");
    assert_eq!(p.state.song_moods_of(&paths[1]), ["keep:Sad", "keep:not:Intense", "not:Chill", "Happy"]);
    assert_eq!(moods_of(&p, 1), ["Sad", "Happy"]);
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk", "Ember"]);
    assert_eq!(playerstate::load(None).song_moods, p.state.song_moods, "several kept in player.json");
    // (Dusk, just like it, was edited before: it does not follow into Happy)
    assert_eq!(moods_of(&p, 0), sad_chill);
    // ---- the menu ticks every mood Dusk is in: Sad, ticked, takes it out of Sad; Ember, just
    // like it, keeps the Sad the analysis gave it, since the user edited it (2.43)
    menu_item(&ctx, &mut p, "Dusk", Some("Add to Mood"), "Sad");
    assert_eq!((moods_of(&p, 0), p.moods.map[&paths[0]].by), (vec!["Chill".to_string()], moods::BY_YOU));
    assert_eq!(moods_of(&p, 1), ["Sad", "Happy"]);
    assert_eq!(listed(&ctx, &mut p, &titles), ["Ember"]);
    // nor does a new analysis change an edited song
    let heard = p.moods.analysed.clone();
    Arc::make_mut(&mut p.moods.analysed).values_mut().for_each(|m| m.mood = "Intense".into());
    p.moods_changed();
    assert_eq!((moods_of(&p, 0), moods_of(&p, 1)), (vec!["Chill".to_string()], vec!["Sad".to_string(), "Happy".into()]));
    p.moods.analysed = heard;
    // a song edited before 2.43 keeps from now on what it is shown with
    p.state.song_moods.insert(paths[2].clone(), vec!["Happy".into()]);
    p.moods_changed();
    assert_eq!(p.state.song_moods_of(&paths[2]), ["Happy", "keep:Intense", "keep:not:Sad", "keep:not:Chill"]);
    assert_eq!(playerstate::load(None).song_moods, p.state.song_moods);
    p.set_song_mood(&paths[2..], "");

    // ---- taken out of the mood the analysis gave: in no mood
    p.go(Page::Mood("mood", "Intense".into()));
    menu_item(&ctx, &mut p, "Rush", None, "Remove from this mood");
    assert_eq!((p.moods.map[&paths[2]].mood.as_str(), p.moods.map[&paths[2]].by), ("", moods::BY_YOU));
    assert_eq!(crate::moodpages::detail_rows(p.moods.map.get(&paths[2]))[0].1, "In no mood: you took it out of its mood.");
    assert!(listed(&ctx, &mut p, &titles).is_empty());

    // ---- Back to the Analysis: the choices are forgotten
    p.go(Page::Mood("mood", "Chill".into()));
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk"]);
    menu_item(&ctx, &mut p, "Dusk", Some("Add to Mood"), "Back to the Analysis");
    assert!(p.state.song_moods_of(&paths[0]).is_empty());
    // (the analysis's Sad again, and Happy learned from Ember's choice: it follows again)
    assert_eq!((moods_of(&p, 0), p.moods.map[&paths[0]].by), (vec!["Sad".to_string(), "Happy".into()], moods::BY_LEARNING));
    assert!(listed(&ctx, &mut p, &titles).is_empty());

    // several songs at once: the same choice for all of them, beside their own moods
    p.set_song_mood(&paths, "Happy");
    assert!(paths.iter().all(|x| p.moods.map[x].in_mood("Happy") && p.moods.map[x].by == moods::BY_YOU));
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

/// 2.44: moods of the user's own: New Mood… in Add to Mood and on the Moods page, filled by
/// the app too or only by the user, renamed and deleted.
#[test]
fn moods_of_the_users_own_244() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-moods244-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let titles = ["Dusk", "Ember", "Glow", "Haze", "Rush"];
    let paths: Vec<String> = titles.iter().enumerate().map(|(i, t)| song(&music, i, t)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == titles.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
    // four songs that sound alike, and Rush, which does not
    let mut found = HashMap::new();
    for (i, path) in paths.iter().enumerate() {
        let (sound, m) = if i < 4 { (vec![127, 0], analysed(80, -22.0, "minor", 1200.0)) } else { (vec![0, 127], analysed(150, -8.0, "minor", 3000.0)) };
        found.insert(path.clone(), Mood { sound, ..m });
    }
    p.moods.analysed = Arc::new(found);
    p.moods_changed();

    // ---- New Mood… in a song's Add to Mood: the song goes into it
    p.go(Page::Mood("mood", "Sad".into()));
    menu_item(&ctx, &mut p, "Dusk", Some("Add to Mood"), "New Mood…");
    let t = settle(&ctx, &mut p);
    for text in ["New Mood", "The app adds songs that sound like the ones I put in", "Only songs I add"] {
        last(&t, text);
    }
    // (a name that is taken is refused, and the dialog stays)
    p.name_dialog.as_mut().unwrap().text = "sad".into();
    let ok = last(&settle(&ctx, &mut p), "OK");
    press(&ctx, &mut p, ok, PointerButton::Primary);
    last(&settle(&ctx, &mut p), "There is already a mood called “sad”.");
    p.name_dialog.as_mut().unwrap().text = "Night Drive".into();
    let ok = last(&settle(&ctx, &mut p), "OK");
    press(&ctx, &mut p, ok, PointerButton::Primary);
    assert!(p.name_dialog.is_none());
    assert_eq!(p.moods.map[&paths[0]].moods().collect::<Vec<_>>(), ["Sad", "Night Drive"], "with the mood it had");

    // ---- the third song in it: the app adds the one that sounds like them
    menu_item(&ctx, &mut p, "Ember", Some("Add to Mood"), "Night Drive");
    p.go(Page::Mood("mood", "Night Drive".into()));
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk", "Ember"]);
    p.set_song_mood(&paths[2..3], "Night Drive");
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk", "Ember", "Glow", "Haze"]);

    // ---- Edit Mood…: another name, and only the user's songs; a tab's rule follows the name
    let rule = realhires::smarttabs::Rule { field: "mood".into(), op: "is".into(), value: realhires::json::Value::Str("Night Drive".into()) };
    p.save_tab(&realhires::smarttabs::Tab { rules: vec![rule], ..realhires::smarttabs::Tab::new("Driving") }, None).unwrap();
    settle(&ctx, &mut p);
    let edit = p.moods.own_rects.iter().find(|(k, _)| *k == "edit").unwrap().1.center();
    press(&ctx, &mut p, edit, PointerButton::Primary);
    let t = settle(&ctx, &mut p);
    press(&ctx, &mut p, last(&t, "Only songs I add"), PointerButton::Primary);
    p.name_dialog.as_mut().unwrap().text = "Late Night".into();
    let ok = last(&settle(&ctx, &mut p), "OK");
    press(&ctx, &mut p, ok, PointerButton::Primary);
    assert_eq!(p.page, Page::Mood("mood", "Late Night".into()));
    assert_eq!(listed(&ctx, &mut p, &titles), ["Dusk", "Ember", "Glow"]);
    assert_eq!(p.tabs[0].rules[0].value.as_str(), Some("Late Night"));

    // ---- the Moods page: its card with the number of songs, and New Mood…
    p.go(Page::Moods);
    let t = settle(&ctx, &mut p);
    for text in ["Your Moods", "New Mood…", "Late Night", "Only songs you add"] {
        last(&t, text);
    }
    assert_eq!(p.own_mood_counts(), [3]);
    let new = p.moods.own_rects[0].1.center();
    press(&ctx, &mut p, new, PointerButton::Primary);
    p.name_dialog.as_mut().unwrap().text = "Slow".into(); // (a tempo's name is free)
    let ok = last(&settle(&ctx, &mut p), "OK");
    press(&ctx, &mut p, ok, PointerButton::Primary);
    assert_eq!(p.page, Page::Mood("mood", "Slow".into()));
    last(&settle(&ctx, &mut p), "No song is in this mood yet.");

    // ---- kept on disk, and Delete Mood…: the songs keep their other moods
    let saved = playerstate::load(None);
    assert_eq!(saved.own_moods.iter().map(|o| (o.name.as_str(), o.auto)).collect::<Vec<_>>(), [("Late Night", false), ("Slow", true)]);
    p.go(Page::Mood("mood", "Late Night".into()));
    settle(&ctx, &mut p);
    let delete = p.moods.own_rects.iter().find(|(k, _)| *k == "delete").unwrap().1.center();
    press(&ctx, &mut p, delete, PointerButton::Primary);
    let yes = last(&settle(&ctx, &mut p), "Delete");
    press(&ctx, &mut p, yes, PointerButton::Primary);
    assert_eq!(p.page, Page::Moods);
    assert_eq!(p.moods.map[&paths[0]].moods().collect::<Vec<_>>(), ["Sad"]);
    assert_eq!(playerstate::load(None).own_moods.len(), 1);
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
