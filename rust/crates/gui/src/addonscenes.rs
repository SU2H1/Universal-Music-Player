//! The scene an add-on shows when an album is clicked (the test; `addonscene.rs`), headlessly in a
//! 1024 x 768 window: without the add-on a click on an album opens its page; with it the scene
//! stands there and the album plays from its first song; Show album, Esc and Back leave it,
//! links to the album open the page alone, a song of the album that plays goes on, a scene
//! that is not valid leaves the page, and so does the add-on switched off.  Then a scene with
//! every kind of shape (a record on a turntable, as the Vinyl player add-on's) is drawn: the
//! record turns while the album plays and stands still while it is paused, and the needle
//! follows the album.

use egui::{pos2, vec2, Event, Key, PointerButton, Pos2, Rect};
use realhires::addons::{self as a, Status};
use realhires::addonscene::Scene;
use realhires::settings::Settings;
use realhires::{i18n, json, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

fn song(music: &std::path::Path, album: &str, n: usize, title: &str) -> String {
    let d = music.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{n:02} {title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=30", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Lark".into(), format!("album={album}"), format!("track={n}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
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
    let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

fn has(texts: &[(String, Rect)], text: &str) -> bool {
    texts.iter().any(|(t, _)| t == text)
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Clicks the album's card on the Albums page.
fn click_album(ctx: &egui::Context, p: &mut Player, title: &str) {
    p.go(Page::Albums);
    let t = settle(ctx, p);
    let name = t.iter().rev().find(|(s, r)| s == title && r.left() > 200.0).map(|(_, r)| r.center()).expect("the album's card");
    click(ctx, p, name - vec2(0.0, 80.0));
}

fn escape(ctx: &egui::Context, p: &mut Player) {
    let key = |pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
    run(ctx, p, vec![key(true)]);
    run(ctx, p, vec![key(false)]);
}

fn playing(p: &Player) -> Option<&str> {
    p.now.as_ref().filter(|n| n.active).map(|n| n.path.as_str())
}

/// A record that slides out of its jacket onto a turntable and turns; every kind of shape.
const TURNTABLE: &str = r##"{"width": 1000, "height": 540, "play_at": 0.8, "groups": [
    {"x": 705, "y": 262, "items": [
        {"shape": "shadow", "w": 550, "h": 440, "blur": 40, "alpha": 0.4},
        {"shape": "rect", "w": 550, "h": 440, "corner": 16, "color": "#8a5a36", "color2": "#5b3820"}]},
    {"keys": [{"t": 0, "x": 500, "y": 262, "alpha": 0}, {"t": 0.2, "alpha": 1}, {"t": 0.6, "x": 655}],
     "spin": {"rpm": 33.3, "from": 0.6},
     "items": [
        {"shape": "shadow", "r": 148, "blur": 18, "alpha": 0.4, "still": true},
        {"shape": "circle", "r": 148, "color": "#1b1b1d", "color2": "#0c0c0d"},
        {"shape": "rings", "r": 143, "inner": 64, "count": 30, "width": 0.8, "color": "#ffffff12"},
        {"shape": "sheen", "r": 145, "inner": 52, "angle": -52, "width": 60, "color": "#ffffff3c", "still": true},
        {"shape": "cover", "size": 104, "round": true},
        {"shape": "ring", "r": 52, "width": 1.4, "color": "#00000080"}]},
    {"keys": [{"t": 0, "x": 500, "y": 262}, {"t": 0.6, "x": 205}], "items": [
        {"shape": "cover", "size": 300, "corner": 3},
        {"shape": "text", "text": "Morning", "y": 180, "size": 22, "width": 340, "bold": true, "color": "text"}]},
    {"x": 898, "y": 118, "needle": {"at": 0.7, "from": 30, "to": 46}, "items": [
        {"shape": "line", "points": [[0, -30], [0, 240]], "width": 7, "color": "accent"}]}
]}"##;

#[test]
fn an_album_clicked_shows_the_add_ons_scene_and_plays() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-addonscenes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::remove_var(a::ADDONS_ENV);
    let Some(built) = a::test_addons::build(&tmp.join("built")) else { return };
    let music = tmp.join("Music");
    let dawn = song(&music, "Morning", 1, "Dawn");
    let noon = song(&music, "Morning", 2, "Noon");
    let dusk = song(&music, "Broken", 1, "Dusk");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());
    let key = |p: &Player, title: &str| p.lib.albums.iter().find(|x| x.title == title).unwrap().key.clone();
    let (morning, broken) = (key(&p, "Morning"), key(&p, "Broken"));

    // ---- without an add-on that shows scenes: the page, and nothing plays
    click_album(&ctx, &mut p, "Morning");
    assert_eq!(p.page, Page::Album(morning.clone()));
    let t = settle(&ctx, &mut p);
    assert!(p.scene.shown.is_none() && has(&t, "Album Properties…") && playing(&p).is_none());

    // ---- with it: the scene in the page's place, the bar and the sidebar as they were
    let manifest = a::Manifest::parse(r#"{"id": "test.scene", "name": "Test Scene", "version": "1.0", "scene": true}"#).unwrap();
    p.addons.list.install(&built["scene"], manifest).unwrap();
    run_until(&ctx, &mut p, "the add-on", |p| p.addons.list.status("test.scene") == Status::Running);
    p.go(Page::Settings);
    p.settings_group = crate::pages::settings_tab_of(crate::pages::ADDONS_GROUP);
    assert!(has(&settle(&ctx, &mut p), "Shows an animation when you click an album."));
    click_album(&ctx, &mut p, "Morning");
    run_until(&ctx, &mut p, "the scene", |p| p.scene.shown.is_some());
    let t = settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Album(morning.clone()));
    assert!(has(&t, "Scene of Morning") && has(&t, "Show album") && !has(&t, "Album Properties…"), "{t:?}");
    run_until(&ctx, &mut p, "the album playing", |p| p.is_playing());
    assert_eq!(playing(&p), Some(dawn.as_str()), "from its first song");

    // ---- Show album: the page; the music goes on
    let at = p.scene.songs_button.expect("the button").center();
    click(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(p.scene.shown.is_none() && has(&t, "Album Properties…") && has(&t, "Noon"));
    assert_eq!(playing(&p), Some(dawn.as_str()));

    // ---- clicked again while its second song plays: that song goes on; Esc shows the page
    p.next();
    run_until(&ctx, &mut p, "the second song", |p| playing(p) == Some(noon.as_str()));
    click_album(&ctx, &mut p, "Morning");
    run_until(&ctx, &mut p, "the scene again", |p| p.scene.shown.as_ref().is_some_and(|s| s.started));
    assert_eq!(playing(&p), Some(noon.as_str()));
    escape(&ctx, &mut p);
    assert!(p.scene.shown.is_none() && has(&settle(&ctx, &mut p), "Album Properties…"));

    // ---- another page ends it, and coming back shows the page alone
    click_album(&ctx, &mut p, "Morning");
    run_until(&ctx, &mut p, "the scene once more", |p| p.scene.shown.is_some());
    p.go(Page::AllSongs);
    settle(&ctx, &mut p);
    assert!(p.scene.shown.is_none());
    p.go_back();
    assert!(p.page == Page::Album(morning.clone()) && has(&settle(&ctx, &mut p), "Album Properties…"));

    // ---- a scene that is not valid: the page
    click_album(&ctx, &mut p, "Broken");
    assert_eq!(p.page, Page::Album(broken));
    run_until(&ctx, &mut p, "the page", |p| !p.scene.waits());
    assert!(p.scene.shown.is_none() && has(&settle(&ctx, &mut p), "Album Properties…"));
    assert_ne!(playing(&p), Some(dusk.as_str()));

    // ---- a record on a turntable, moving
    let scene = Scene::parse(json::parse(TURNTABLE).as_ref().unwrap()).expect("the scene");
    p.scene.animate = true;
    p.engine.pause();
    p.go(Page::Album(morning.clone()));
    p.scene.show_for_test(morning.clone(), scene, vec![dawn.clone(), noon.clone()]);
    assert!(has(&settle(&ctx, &mut p), "Show album"));
    assert!(!p.scene.shown.as_ref().unwrap().started && !p.is_playing(), "the music waits for the needle");
    run_until(&ctx, &mut p, "the needle", |p| p.scene.shown.as_ref().unwrap().started);
    run_until(&ctx, &mut p, "the paused song going on", |p| p.is_playing());
    assert_eq!(playing(&p), Some(noon.as_str()));
    let speed = |p: &Player| p.scene.shown.as_ref().unwrap().turns.iter().map(|t| t.1).fold(0.0f32, f32::max);
    run_until(&ctx, &mut p, "the record turning", |p| speed(p) > 3.0);
    let needle = |p: &Player| p.scene.shown.as_ref().unwrap().turns.iter().map(|t| t.2).fold(0.0f32, f32::max);
    run_until(&ctx, &mut p, "the needle in the second half of the record", |p| needle(p) > 37.0);
    assert!(needle(&p) < 47.0);
    p.engine.pause();
    run_until(&ctx, &mut p, "the record standing still", |p| speed(p) < 0.05);

    // ---- switched off: the page alone
    p.addons.list.set_on("test.scene", false);
    click_album(&ctx, &mut p, "Morning");
    assert!(p.scene.shown.is_none() && !p.scene.waits() && has(&settle(&ctx, &mut p), "Album Properties…"));

    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
