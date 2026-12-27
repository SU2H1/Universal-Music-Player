//! 2.44: an add-on's stage (the test; `addonstage.rs`), headlessly in a 1024 x 768 window with the
//! test add-on "Test Stage": opened from a song's menu it covers the window and plays the song;
//! its controls (a choice, a number, buttons) reach the add-on; at the song's end the music stops
//! and the stage stays; the next song follows again once it is closed, by the add-on, with Esc or
//! because the add-on was switched off; Settings → Add-ons opens it too. 2.46: the sidebar opens it
//! without a song, and the song is chosen on the stage, from the player's list with its search box.
//! 2.47: a stage that is the whole screen: no bar, the add-on's own search field, list that
//! scrolls, slider and buttons. 2.50: the add-on chooses the output device.

use egui::{pos2, Color32, Event, Key};
use realhires::addons::{self as a, Status};
use realhires::addonstage::Shape;
use realhires::i18n;
use realhires::settings::Settings;

use crate::addons27::{add_ons_page, addon_command, button, click, has, isolate, run, run_until, settle};
use crate::decks242::song;
use crate::player::{Page, Player};

/// The sentence of the stage shown.
fn says(p: &Player, what: &str) -> bool {
    let Some(stage) = p.addons.stage.as_ref().and_then(|s| s.shown.as_ref()) else { return false };
    stage.shapes.iter().any(|s| matches!(s, Shape::Text { text, .. } if text.contains(what)))
}

/// The colour that `what` is drawn in.
fn colour_of(ctx: &egui::Context, p: &mut Player, what: &str) -> Color32 {
    fn walk(shape: &egui::Shape, what: &str) -> Option<Color32> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == what => {
                let own = t.galley.job.sections[0].format.color;
                Some(if own == Color32::PLACEHOLDER { t.fallback_color } else { own })
            }
            egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, what)),
            _ => None,
        }
    }
    let screen = egui::Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1024.0, 768.0));
    let out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| p.ui(ui));
    let found = out.shapes.iter().find_map(|s| walk(&s.shape, what));
    out.drop_without_applying_deltas();
    found.unwrap_or_else(|| panic!("{what:?} is not drawn"))
}

/// The list of songs is on the stage.
fn lists(p: &Player) -> bool {
    p.addons.stage.as_ref().and_then(|s| s.shown.as_ref()).is_some_and(|s| s.songs.is_some())
}

#[test]
fn an_add_on_stage_covers_the_window_and_holds_the_music_244() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-addonstages-{}", std::process::id()));
    isolate(&tmp);
    let Some(built) = a::test_addons::build(&tmp.join("built")) else { return };
    let music = tmp.join("Music");
    let dawn = song(&music, "Morning", 1, "Dawn");
    let noon = song(&music, "Morning", 2, "Noon");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 2 && !p.library_updating());
    let manifest = a::probe_here(&built["stage"]).unwrap();
    p.addons.list.install(&built["stage"], manifest).unwrap();
    run_until(&ctx, &mut p, "the start", |p| p.addons.list.status("test.stage") == Status::Running);
    let playing = |p: &Player| p.now.as_ref().filter(|n| n.active).map(|n| n.path.clone());

    // ---- 2.46: from the sidebar with nothing playing: the list of songs with its search box,
    // ready to type in; the song clicked plays on the stage; another one is chosen from there
    let key = "addon:test.stage".to_string();
    assert!(p.sidebar_available().contains(&key) && p.library_available().contains(&key));
    p.go(Page::AllSongs);
    settle(&ctx, &mut p);
    assert!(p.now.is_none());
    button(&ctx, &mut p, "Test Stage");
    run_until(&ctx, &mut p, "the list", |p| lists(p));
    let t = settle(&ctx, &mut p);
    for text in ["Pick one", "Search your songs", "Dawn", "Noon"] {
        assert!(has(&t, text), "{text:?} is shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    }
    assert!(!has(&t, "All Songs") && p.page == Page::AllSongs, "the page behind it stays");
    run(&ctx, &mut p, vec![Event::Text("noo".into())]);
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Noon") && !has(&t, "Dawn"));
    button(&ctx, &mut p, "Noon");
    run_until(&ctx, &mut p, "Noon chosen", |p| says(p, "Noon is playing") && !lists(p));
    assert_eq!(playing(&p), Some(noon.clone()));
    p.engine.pause();
    settle(&ctx, &mut p);
    button(&ctx, &mut p, "Another");
    run_until(&ctx, &mut p, "the list again", |p| lists(p));
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Dawn") && has(&t, "Noon"), "the search box is empty again");
    button(&ctx, &mut p, "Dawn");
    run_until(&ctx, &mut p, "Dawn chosen", |p| says(p, "Dawn is playing") && !lists(p));
    p.engine.pause();
    settle(&ctx, &mut p);
    button(&ctx, &mut p, "Leave");
    run_until(&ctx, &mut p, "the stage closed", |p| p.addons.stage.is_none());

    // ---- from a song's menu: the stage in place of the whole window, and the song plays
    p.go(Page::AllSongs);
    addon_command(&ctx, &mut p, "Dawn", "Open the stage");
    run_until(&ctx, &mut p, "Dawn on the stage", |p| says(p, "Dawn is playing"));
    assert_eq!(playing(&p), Some(dawn.clone()));
    p.engine.pause();
    let t = settle(&ctx, &mut p);
    for text in ["sing", "voice", " along", "Mic", "Left", "The cover", "Find", "Level", "Again", "Leave"] {
        assert!(has(&t, text), "{text:?} is shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    }
    assert!(!has(&t, "All Songs"), "nothing of the page behind it");
    let inside = |r: egui::Rect| r.left() >= 0.0 && r.right() <= 1024.0 && r.bottom() <= 768.0;
    for (key, r) in p.addons.stage.as_ref().unwrap().rects() {
        assert!(inside(*r), "{key} fits: {r:?}");
    }

    // ---- its controls: a choice, a number that is saved, a button that plays from second 5
    button(&ctx, &mut p, "Left");
    button(&ctx, &mut p, "Right");
    run_until(&ctx, &mut p, "the choice", |p| says(p, "mic Right"));
    settle(&ctx, &mut p);
    let level = p.addons.stage.as_ref().unwrap().rects()["level"];
    click(&ctx, &mut p, pos2(level.left() + 45.0, level.center().y));
    run_until(&ctx, &mut p, "the number", |p| says(p, "changed level"));
    let saved = |p: &Player| p.addons.list.entry("test.stage").unwrap().settings.get("level").and_then(|v| v.as_f64()).unwrap();
    run_until(&ctx, &mut p, "the setting", |p| (saved(p) - 5.0).abs() < 1.1);
    button(&ctx, &mut p, "Again");
    run_until(&ctx, &mut p, "the fifth second", |p| p.is_playing() && p.engine.position().is_some_and(|s| s >= 5.0));

    // ---- Dawn ends with Noon behind it in the queue: the stage stays, and nothing follows
    p.queue_songs(&[noon.clone()], false);
    p.engine.seek(19.0);
    run_until(&ctx, &mut p, "the end", |p| says(p, "Dawn is stopped") && says(p, ", over"));
    assert!(playing(&p).is_none());
    // ---- Next plays Noon; closed by the add-on, the page is there again and the music goes on
    p.next();
    run_until(&ctx, &mut p, "Noon on the stage", |p| says(p, "Noon is playing"));
    assert!(!says(&p, ", over"));
    p.engine.pause();
    button(&ctx, &mut p, "Leave");
    run_until(&ctx, &mut p, "the stage closed", |p| p.addons.stage.is_none());
    assert!(has(&settle(&ctx, &mut p), "All Songs") && playing(&p) == Some(noon.clone()));

    // ---- without the stage the next song follows by itself
    p.play_list(vec![dawn.clone(), noon.clone()], Some(&dawn), "Songs");
    run_until(&ctx, &mut p, "Dawn", |p| p.is_playing());
    p.engine.seek(19.0);
    run_until(&ctx, &mut p, "Noon after it", |p| playing(p).as_ref() == Some(&noon));
    p.engine.pause();

    // ---- 2.47: the stage is the whole screen, without a bar of the player's: words typed into
    // its field bring the songs that match, the list scrolls, its button plays the song found
    p.open_addon_stage("test.stage");
    run_until(&ctx, &mut p, "the stage with its bar", |p| says(p, "Noon is paused"));
    settle(&ctx, &mut p);
    button(&ctx, &mut p, "Whole");
    run_until(&ctx, &mut p, "the whole screen", |p| says(p, "2 found"));
    let t = settle(&ctx, &mut p);
    for text in ["Again", "Leave", "Level", "All Songs"] {
        assert!(!has(&t, text), "{text:?} is gone: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    }
    assert!(has(&t, "Take Dawn"));
    // (the field's hint is as light as its words, also where the player's window is light)
    p.set_theme("Light");
    settle(&ctx, &mut p);
    assert_eq!(colour_of(&ctx, &mut p, "Type here"), Color32::WHITE.gamma_multiply(0.55));
    let placed = |p: &Player, key: &str| p.addons.stage.as_ref().unwrap().placed()[key];
    run(&ctx, &mut p, vec![Event::Text("noo".into())]);
    run_until(&ctx, &mut p, "Noon found", |p| says(p, "changed words") && says(p, "1 found"));
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Take Noon"));
    let list = placed(&p, "found");
    let before = placed(&p, "pick");
    run(&ctx, &mut p, vec![Event::PointerMoved(list.center())]);
    let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -40.0), phase: egui::TouchPhase::Move, modifiers: Default::default(), source: egui::MouseWheelSource::Unknown };
    run(&ctx, &mut p, vec![wheel]);
    run_until(&ctx, &mut p, "the list moved", |p| says(p, "moved 40"));
    settle(&ctx, &mut p);
    let pick = placed(&p, "pick");
    assert!((before.top() - pick.top() - 40.0).abs() < 1.0, "{before:?} {pick:?}");
    click(&ctx, &mut p, pick.center());
    run_until(&ctx, &mut p, "Noon from its beginning", |p| p.is_playing() && says(p, "changed pick"));
    p.engine.pause();
    settle(&ctx, &mut p);
    let seek = placed(&p, "seek");
    click(&ctx, &mut p, seek.center());
    run_until(&ctx, &mut p, "the middle of the song", |p| p.engine.position().is_some_and(|s| (9.0..11.5).contains(&s)));
    settle(&ctx, &mut p);
    let full = placed(&p, "full");
    click(&ctx, &mut p, full.center());
    run_until(&ctx, &mut p, "full screen", |p| says(p, ", full"));
    click(&ctx, &mut p, full.center());
    run_until(&ctx, &mut p, "a window again", |p| says(p, "moved 40") && !says(p, ", full"));
    let leave = placed(&p, "leave");
    click(&ctx, &mut p, leave.center());
    run_until(&ctx, &mut p, "the stage closed", |p| p.addons.stage.is_none());

    // ---- 2.50: an add-on lists the outputs and chooses one: the setting Output device
    let bridge = p.addons.list.bridge.clone();
    bridge.set_outputs(std::sync::Arc::new(|| vec!["Living Room".to_string()]));
    for name in ["Living Room", ""] {
        let request = format!(r#"{{"call": "sound_output", "output": "{name}"}}"#);
        assert!(bridge.answer("test.stage", &request).get("error").is_none());
        run_until(&ctx, &mut p, "the output", |p| p.scanner.cfg.output_device == name);
        assert_eq!(realhires::settings::load(None).output_device, name);
        settle(&ctx, &mut p);
        assert_eq!(bridge.answer("test.stage", r#"{"call": "sound_outputs"}"#).get("output").and_then(|v| v.as_str()), Some(name));
    }

    // ---- Settings → Add-ons; Esc; and an add-on switched off takes its stage with it
    add_ons_page(&ctx, &mut p);
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Shows a screen of its own over the player while a song plays."));
    button(&ctx, &mut p, "Open its screen");
    run_until(&ctx, &mut p, "the stage again", |p| says(p, "Noon is paused"));
    run(&ctx, &mut p, vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    assert!(p.addons.stage.is_none());
    p.open_addon_stage("test.stage");
    run_until(&ctx, &mut p, "the stage once more", |p| says(p, "Noon is paused"));
    p.addons.list.set_on("test.stage", false);
    settle(&ctx, &mut p);
    assert!(p.addons.stage.is_none());
    p.engine.stop();
}
