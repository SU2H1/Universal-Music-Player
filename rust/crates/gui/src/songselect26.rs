//! 2.6 items 1k and 1l in the egui player (the tests; Rust app only), headlessly in a
//! 1024 x 768 window like the CI runners' screens.
//!
//! 1k: in All Songs a click chooses a song, Ctrl/Cmd-click adds one, Shift-click chooses a
//! range from the last song clicked, Ctrl/Cmd+A the whole list and Esc forgets the choice;
//! a right click on one of the chosen songs opens their menu ("3 songs chosen"), whose Like
//! likes all of them, while a right click on another song chooses it alone; the Delete key
//! asks about every chosen song; and in Up Next two rows chosen with Ctrl/Cmd-click leave it
//! with the Delete key.  1l: Properties… for the chosen songs opens one window for them ("3
//! songs", "Several values" where their titles differ), and a genre typed there is written
//! to the three songs only, their titles kept.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::collections::HashSet;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{ConfirmAction, Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;
const TITLES: [&str; 6] = ["Song A", "Song B", "Song C", "Song D", "Song E", "Song F"];

fn song(dir: &std::path::Path, n: usize, title: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{n:02}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=2", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Band".to_string(), "album=Album".to_string(), format!("track={}", n + 1), "genre=Pop".to_string()];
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
    run(ctx, p, vec![]);
    run(ctx, p, vec![])
}

fn press(at: Pos2, b: PointerButton, pressed: bool, modifiers: egui::Modifiers) -> Event {
    Event::PointerButton { pos: at, button: b, pressed, modifiers }
}

/// A click with these modifiers held (Ctrl/Cmd, Shift), the release in a later frame.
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

fn key(k: egui::Key, modifiers: egui::Modifiers) -> Event {
    Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers }
}

/// The middle of the row of the song titled `title` in the page's list.
fn row(side: Rect, t: &[(String, Rect)], title: &str) -> Pos2 {
    t.iter()
        .filter(|(s, r)| s == title && r.left() >= side.right() && r.top() > 60.0 && r.bottom() < H - 70.0)
        .map(|(_, r)| r.center())
        .next()
        .unwrap_or_else(|| panic!("no row of {title}"))
}

fn text_at(t: &[(String, Rect)], s: &str) -> Pos2 {
    t.iter().rev().find(|(x, _)| x == s).unwrap_or_else(|| panic!("{s:?} is not shown")).1.center()
}

fn tag(path: &str, k: &str) -> String {
    realhires::probe::probe(path).unwrap().tags.iter().find(|(x, _)| x == k).map(|(_, v)| v.clone()).unwrap_or_default()
}

#[test]
fn choose_26_several_songs_and_act_on_all_of_them() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-songselect26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let files: Vec<String> = TITLES.iter().enumerate().map(|(n, t)| song(&music, n, t)).collect();
    let ctx = egui::Context::default();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == TITLES.len() && !p.library_updating());
    let set = |idx: &[usize]| -> HashSet<String> { idx.iter().map(|&i| files[i].clone()).collect() };
    let cmd = egui::Modifiers::COMMAND;
    let shift = egui::Modifiers::SHIFT;

    p.go(Page::AllSongs);
    let t = settle(&ctx, &mut p);
    let side = p.layout_ui.sidebar_rect.expect("the sidebar");
    // a click, Ctrl/Cmd-click adds, Shift-click a range from the last one clicked
    click(&ctx, &mut p, row(side, &t, "Song A"));
    assert_eq!(p.selected_songs, set(&[0]));
    click_mod(&ctx, &mut p, row(side, &t, "Song C"), PointerButton::Primary, cmd);
    assert_eq!(p.selected_songs, set(&[0, 2]));
    click_mod(&ctx, &mut p, row(side, &t, "Song E"), PointerButton::Primary, shift);
    assert_eq!(p.selected_songs, set(&[2, 3, 4]), "from Song C, the last one clicked");
    assert_eq!(p.selected_song.as_deref(), Some(files[4].as_str()));

    // a right click on one of them: their menu; Like likes all three
    click_mod(&ctx, &mut p, row(side, &t, "Song D"), PointerButton::Secondary, egui::Modifiers::NONE);
    let m = settle(&ctx, &mut p);
    assert!(m.iter().any(|(s, _)| s == "3 songs chosen"), "{:?}", m.iter().map(|x| &x.0).collect::<Vec<_>>());
    // (2.28, the user's ask: Mark as Instrumental and Add to Audiobooks for the chosen songs too)
    assert!(m.iter().any(|(s, _)| s == "Delete 3 Songs…") && m.iter().any(|(s, _)| s == "Mark as Instrumental"));
    assert!(m.iter().any(|(s, _)| s == "Add to Audiobooks"));
    click(&ctx, &mut p, text_at(&m, "Like"));
    assert!([2, 3, 4].iter().all(|&i| p.state.is_liked(&files[i])) && !p.state.is_liked(&files[0]));
    assert_eq!(p.selected_songs.len(), 3, "the choice stays");

    // a right click on another song chooses it alone, with the one song's menu
    let t = settle(&ctx, &mut p);
    click_mod(&ctx, &mut p, row(side, &t, "Song B"), PointerButton::Secondary, egui::Modifiers::NONE);
    let m = settle(&ctx, &mut p);
    assert_eq!(p.selected_songs, set(&[1]));
    assert!(m.iter().any(|(s, _)| s == "Mark as Instrumental") && !m.iter().any(|(s, _)| s.ends_with("songs chosen")));
    run(&ctx, &mut p, vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    settle(&ctx, &mut p);

    // Ctrl/Cmd+A: the whole list; Esc forgets it
    run(&ctx, &mut p, vec![key(egui::Key::A, cmd)]);
    assert_eq!(p.selected_songs, set(&[0, 1, 2, 3, 4, 5]));
    run(&ctx, &mut p, vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    settle(&ctx, &mut p);
    assert!(p.selected_songs.is_empty());

    // the Delete key asks about every chosen song (Esc: nothing happens)
    let t = settle(&ctx, &mut p);
    click(&ctx, &mut p, row(side, &t, "Song E"));
    click_mod(&ctx, &mut p, row(side, &t, "Song F"), PointerButton::Primary, cmd);
    run(&ctx, &mut p, vec![key(egui::Key::Delete, egui::Modifiers::NONE)]);
    match &p.confirm {
        Some(ConfirmAction::DeleteSongs { paths, .. }) => assert_eq!(paths, &vec![files[4].clone(), files[5].clone()]),
        other => panic!("the question: {other:?}"),
    }
    p.confirm = None;

    // 1l: Properties… for three chosen songs: one window, "Several values" for their titles
    let t = settle(&ctx, &mut p);
    click(&ctx, &mut p, row(side, &t, "Song B"));
    click_mod(&ctx, &mut p, row(side, &t, "Song D"), PointerButton::Primary, shift);
    click_mod(&ctx, &mut p, row(side, &t, "Song C"), PointerButton::Secondary, egui::Modifiers::NONE);
    let m = settle(&ctx, &mut p);
    click(&ctx, &mut p, text_at(&m, "Properties…"));
    let e = p.edit_info.as_ref().expect("the Properties window");
    assert_eq!((e.paths.clone(), e.heading.clone()), (vec![files[1].clone(), files[2].clone(), files[3].clone()], "3 songs".to_string()));
    let several = i18n::tr(crate::editinfo::SEVERAL).to_string();
    let t0 = Instant::now();
    while !settle(&ctx, &mut p).iter().any(|(s, _)| *s == several) {
        assert!(t0.elapsed() < Duration::from_secs(60), "the titles differ: Several values");
        std::thread::sleep(Duration::from_millis(15));
    }
    p.edit_info.as_mut().unwrap().set("genre", "Jazz");
    let t = settle(&ctx, &mut p);
    click(&ctx, &mut p, text_at(&t, "OK"));
    run_until(&ctx, &mut p, "the three songs saved", |_| (1..4).all(|i| tag(&files[i], "genre") == "Jazz"));
    assert_eq!((tag(&files[0], "genre"), tag(&files[4], "genre")), ("Pop".into(), "Pop".into()), "only the chosen songs");
    assert_eq!((1..4).map(|i| tag(&files[i], "title")).collect::<Vec<_>>(), ["Song B", "Song C", "Song D"], "their titles kept");
    p.edit_info = None;

    // Up Next: two rows chosen with Ctrl/Cmd-click leave it with the Delete key
    p.play_list(files.clone(), Some(&files[0]), "Album");
    p.show_up_next = true;
    settle(&ctx, &mut p);
    let up = |p: &Player| p.queue.as_ref().unwrap().up_next(50);
    assert_eq!(up(&p).len(), 5);
    let row_at = |i: usize| ctx.read_response(crate::upnext::row_id("panel", i)).expect("an Up Next row").rect.center();
    click(&ctx, &mut p, row_at(1));
    click_mod(&ctx, &mut p, row_at(3), PointerButton::Primary, cmd);
    assert_eq!(crate::upnext::chosen(&ctx, "panel"), vec![1, 3]);
    assert!(p.selected_songs.is_empty() && p.selected_song.is_none(), "the list's choice is forgotten");
    run(&ctx, &mut p, vec![key(egui::Key::Delete, egui::Modifiers::NONE)]);
    settle(&ctx, &mut p);
    assert_eq!(up(&p), vec![files[1].clone(), files[3].clone(), files[5].clone()], "Song C and Song E left Up Next");
    assert!(p.confirm.is_none(), "no song deleted");

    // Japanese: the menu's first line
    i18n::set_thread_language("日本語");
    assert_eq!(realhires::tr!("{n} songs chosen", n = 3), "3曲を選択中");
    i18n::set_thread_language("en");
    let _ = std::fs::remove_dir_all(&tmp);
}
