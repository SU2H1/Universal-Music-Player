//! 2.52: an add-on's stage that comes by itself (the test; `addonidle.rs`), headlessly in a
//! 1024 x 768 window with the test add-on "Test Idle", which asks to be told after one second:
//! it comes only while a song plays, nobody touches the player and no window is open; a movement
//! of the pointer, a click or a key puts the player back and does nothing else there; it goes when
//! the music ends; opened by hand it stays; a new picture is asked for only when one is due.

use std::time::{Duration, Instant};

use egui::{pos2, Event, Key, PointerButton};
use realhires::addons::{self as a, Status};
use realhires::addonstage::Shape;
use realhires::i18n;
use realhires::settings::Settings;

use crate::addons27::{addon_command, has, isolate, run, run_until, settle};
use crate::decks242::song;
use crate::player::{Page, Player};

/// The sentence of the stage shown.
fn says(p: &Player) -> String {
    let stage = p.addons.stage.as_ref().and_then(|s| s.shown.as_ref());
    let text = stage.and_then(|s| s.shapes.iter().find_map(|s| if let Shape::Text { text, .. } = s { Some(text.clone()) } else { None }));
    text.unwrap_or_default()
}

/// Frames for `seconds`, without a hand on the player.
fn rest(ctx: &egui::Context, p: &mut Player, seconds: f64) {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    while Instant::now() < end {
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn key(key: Key, pressed: bool) -> Event {
    Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() }
}

#[test]
fn an_add_on_stage_comes_when_nobody_uses_the_player_252() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-addonidles-{}", std::process::id()));
    isolate(&tmp);
    let Some(built) = a::test_addons::build(&tmp.join("built")) else { return };
    let music = tmp.join("Music");
    let dawn = song(&music, "Morning", 1, "Dawn");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.library_updating());
    let manifest = a::probe_here(&built["idle"]).unwrap();
    p.addons.list.install(&built["idle"], manifest).unwrap();
    run_until(&ctx, &mut p, "the start", |p| p.addons.list.status("test.idle") == Status::Running);
    p.go(Page::AllSongs);
    let by_itself = |p: &Player| p.addons.stage.as_ref().is_some_and(|s| s.by_idle) && says(p).starts_with("At rest, by itself");
    let play = |ctx: &egui::Context, p: &mut Player| {
        p.play_list(vec![dawn.clone()], None, "Songs");
        run_until(ctx, p, "the song", |p| p.is_playing());
    };

    // ---- nothing plays: it never comes; nor while the song is paused
    rest(&ctx, &mut p, 1.3);
    assert!(p.addons.stage.is_none(), "nothing plays");
    play(&ctx, &mut p);
    p.toggle_play();
    rest(&ctx, &mut p, 1.3);
    assert!(p.addons.stage.is_none(), "the song is paused");

    // ---- a song plays and a hand is on the player: not before it has rested for a second
    p.toggle_play();
    for k in 0..8 {
        run(&ctx, &mut p, vec![Event::PointerMoved(pos2(300.0 + 20.0 * k as f32, 300.0))]);
        rest(&ctx, &mut p, 0.2);
        assert!(p.addons.stage.is_none(), "the pointer moves");
    }
    run_until(&ctx, &mut p, "the stage by itself", by_itself);
    assert!(!has(&settle(&ctx, &mut p), "All Songs"), "it covers the page");
    assert!(p.addons.awake.is_on(), "the display stays on");
    let icon = ctx.run_ui(egui::RawInput::default(), |ui| p.ui(ui)).platform_output.cursor_icon;
    assert_eq!(icon, egui::CursorIcon::None);

    // ---- a picture stands until it is due (20 seconds), or something changes
    rest(&ctx, &mut p, 1.7); // (the window's own movements are over)
    let before = says(&p);
    rest(&ctx, &mut p, 0.5);
    assert_eq!(says(&p), before, "no new picture was asked for");
    p.toggle_play();
    run_until(&ctx, &mut p, "a picture of the paused song", |p| says(p) != before);
    assert!(!p.addons.awake.is_on(), "paused, the display may go off");
    p.toggle_play();
    settle(&ctx, &mut p);
    assert!(p.addons.awake.is_on());

    p.engine.seek(0.5);
    // ---- the slightest tremble is no hand; a movement puts the page back
    let at = pos2(700.0, 400.0);
    run(&ctx, &mut p, vec![Event::PointerMoved(at)]);
    assert!(has(&settle(&ctx, &mut p), "All Songs") && p.addons.stage.is_none() && !p.addons.awake.is_on());
    run_until(&ctx, &mut p, "the stage again", by_itself);
    rest(&ctx, &mut p, 1.7);
    run(&ctx, &mut p, vec![Event::PointerMoved(at + egui::vec2(2.0, 1.0))]);
    settle(&ctx, &mut p);
    assert!(p.addons.stage.is_some());

    // ---- its entry in the sidebar wears the icon it names
    assert_eq!(p.icon_of("addon:test.idle"), crate::icons::Icon::Flame);

    // ---- a key only wakes: Space does not pause
    run(&ctx, &mut p, vec![key(Key::Space, true)]);
    run(&ctx, &mut p, vec![key(Key::Space, false)]);
    settle(&ctx, &mut p);
    assert!(p.addons.stage.is_none() && p.is_playing());

    p.engine.seek(0.5);
    // ---- nor does a click press what lies under it: All Songs' row of Dawn is not opened, and
    // the stage stays until the button is let go
    let row = settle(&ctx, &mut p).iter().find(|(t, _)| t == "Albums").map(|(_, r)| r.center()).expect("the sidebar");
    run(&ctx, &mut p, vec![Event::PointerMoved(row)]);
    run_until(&ctx, &mut p, "the stage once more", by_itself);
    rest(&ctx, &mut p, 1.7);
    let button = |pressed| Event::PointerButton { pos: row, button: PointerButton::Primary, pressed, modifiers: Default::default() };
    run(&ctx, &mut p, vec![button(true)]);
    run(&ctx, &mut p, vec![]);
    assert!(p.addons.stage.is_some());
    run(&ctx, &mut p, vec![button(false)]);
    settle(&ctx, &mut p);
    assert!(p.addons.stage.is_none() && p.page == Page::AllSongs, "the click opened nothing");

    p.engine.seek(0.5);
    // ---- a window is open: it does not come over it
    p.eq_open = true;
    rest(&ctx, &mut p, 1.4);
    assert!(p.addons.stage.is_none(), "the Equalizer is open");
    p.eq_open = false;
    run_until(&ctx, &mut p, "the stage after the window", by_itself);

    // ---- the music ends: the player is back by itself
    p.engine.seek(19.5);
    run_until(&ctx, &mut p, "the end of the music", |p| p.addons.stage.is_none());
    assert!(!p.is_playing());

    // ---- opened by hand it stays whatever the user does, until Esc
    play(&ctx, &mut p);
    addon_command(&ctx, &mut p, "Dawn", "Open by hand");
    run_until(&ctx, &mut p, "the stage by hand", |p| says(p).starts_with("At rest, by hand"));
    run(&ctx, &mut p, vec![Event::PointerMoved(pos2(200.0, 200.0))]);
    run(&ctx, &mut p, vec![Event::PointerMoved(pos2(500.0, 500.0))]);
    settle(&ctx, &mut p);
    assert!(p.addons.stage.as_ref().is_some_and(|s| !s.by_idle));
    run(&ctx, &mut p, vec![key(Key::Escape, true)]);
    assert!(p.addons.stage.is_none());

    // ---- 0 seconds: never again
    addon_command(&ctx, &mut p, "Dawn", "Stay away");
    run_until(&ctx, &mut p, "the add-on's word", |p| p.addons.list.bridge.idle_after("test.idle").is_none());
    rest(&ctx, &mut p, 1.3);
    assert!(p.addons.stage.is_none());
    p.engine.stop();
}
