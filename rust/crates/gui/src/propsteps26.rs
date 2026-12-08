//! 2.6 item 1as in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: Previous and Next in the Properties window step
//! through the list it was opened from, ask about unsaved changes first, and skip songs
//! that left the library.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

const TITLES: [&str; 4] = ["First", "Second", "Third", "Fourth"];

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

fn press_at(ctx: &egui::Context, p: &mut Player, at: Pos2, which: PointerButton) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: which, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: which, pressed: false, modifiers: Default::default() }]);
}

/// Waits until the Properties window shows `title`'s song, ready to edit.
fn showing(ctx: &egui::Context, p: &mut Player, title: &str) -> Vec<(String, Rect)> {
    let t0 = Instant::now();
    loop {
        let texts = run(ctx, p, vec![]);
        if p.edit_info.as_ref().is_some_and(|w| w.heading == title && w.editing()) {
            return settle(ctx, p);
        }
        let now = p.edit_info.as_ref().map(|w| w.heading.clone());
        assert!(t0.elapsed() < Duration::from_secs(30), "the window does not show {title}: {now:?} {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn title_of(path: &str) -> String {
    realhires::probe::probe(path).ok().and_then(|i| i.tags.iter().find(|(k, _)| k == "title").map(|(_, v)| v.clone())).unwrap_or_default()
}

fn text_at(texts: &[(String, Rect)], text: &str) -> Pos2 {
    texts.iter().rev().find(|(t, _)| t == text).map(|(_, r)| r.center()).unwrap_or_else(|| panic!("no {text:?} in {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()))
}

#[test]
fn properties_26_previous_and_next_through_the_list() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-propsteps26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let songs: Vec<String> = TITLES.iter().enumerate().map(|(n, t)| song(&music, n, t)).collect();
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
    // Properties… from the song's menu on its album page: the album's songs as the list
    let key = p.lib.albums.iter().find(|a| a.title == "In Order").map(|a| a.key.clone()).unwrap();
    p.go(Page::Album(key));
    let texts = settle(&ctx, &mut p);
    let row = texts.iter().rev().find(|(t, r)| t == "Second" && r.left() > 200.0).map(|(_, r)| r.center()).expect("the row");
    press_at(&ctx, &mut p, row, PointerButton::Secondary);
    let texts = settle(&ctx, &mut p);
    click(&ctx, &mut p, text_at(&texts, "Properties…"));
    let texts = showing(&ctx, &mut p, "Second");
    assert!(texts.iter().any(|(t, _)| t == "2 of 4"), "the song's place in the list");
    let w = p.edit_info.as_ref().unwrap();
    assert_eq!((w.list.clone(), w.at), (songs.clone(), 1));
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H));
    assert!(w.step_rects.iter().all(|r| r.is_some_and(|r| screen.contains_rect(r))), "Previous and Next on the screen");
    // Next without changes: the next song at once
    let next = p.edit_info.as_ref().unwrap().step_rects[1].unwrap().center();
    click(&ctx, &mut p, next);
    let texts = showing(&ctx, &mut p, "Third");
    assert!(texts.iter().any(|(t, _)| t == "3 of 4"));
    // with a change: the question first; Discard Changes goes on and writes nothing
    p.edit_info.as_mut().unwrap().set("title", "Third (edited)");
    let next = p.edit_info.as_ref().unwrap().step_rects[1].unwrap().center();
    click(&ctx, &mut p, next);
    let texts = settle(&ctx, &mut p);
    assert!(texts.iter().any(|(t, _)| t == crate::editinfo::UNSAVED), "the question");
    assert_eq!(p.edit_info.as_ref().unwrap().heading, "Third", "still the same song");
    // Stay Here keeps the change
    click(&ctx, &mut p, text_at(&texts, "Stay Here"));
    assert_eq!(p.edit_info.as_ref().unwrap().text[0], "Third (edited)");
    // (the window takes a frame to shrink back without the question)
    settle(&ctx, &mut p);
    let next = p.edit_info.as_ref().unwrap().step_rects[1].unwrap().center();
    click(&ctx, &mut p, next);
    let texts = settle(&ctx, &mut p);
    click(&ctx, &mut p, text_at(&texts, "Discard Changes"));
    showing(&ctx, &mut p, "Fourth");
    assert_eq!(title_of(&songs[2]), "Third", "nothing written");
    assert!(!p.edit_info.as_ref().unwrap().can_step(1), "the last song has no Next");
    // Save and Go On: saved, then the song before
    p.edit_info.as_mut().unwrap().set("title", "Fourth (edited)");
    let prev = p.edit_info.as_ref().unwrap().step_rects[0].unwrap().center();
    click(&ctx, &mut p, prev);
    let texts = settle(&ctx, &mut p);
    click(&ctx, &mut p, text_at(&texts, "Save and Go On"));
    showing(&ctx, &mut p, "Third");
    assert_eq!(title_of(&songs[3]), "Fourth (edited)", "saved before going on");
    // a song that left the library is skipped: Previous from Third goes to First
    // (on Windows another thread may still have it open for a moment: `embed::retrying()`,
    // as the app removes files; CI once failed here with "being used by another process")
    realhires::embed::retrying(&[songs[1].as_str()], None, || std::fs::remove_file(&songs[1])).unwrap();
    let prev = p.edit_info.as_ref().unwrap().step_rects[0].unwrap().center();
    click(&ctx, &mut p, prev);
    let texts = showing(&ctx, &mut p, "First");
    assert!(texts.iter().any(|(t, _)| t == "1 of 4"));
    assert!(!p.edit_info.as_ref().unwrap().can_step(-1));
    // Japanese
    i18n::set_thread_language("日本語");
    assert_eq!(realhires::tr!("Save and Go On"), "保存して次へ");
    i18n::set_thread_language("en");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
