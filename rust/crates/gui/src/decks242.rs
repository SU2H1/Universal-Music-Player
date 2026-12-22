//! 2.42 in the egui player (the test), headlessly in a 1024 x 768 window: an add-on's window
//! (`addonpanel.rs`, with the test add-on "Test Decks") opened from a song's menu, a song chosen
//! from its list, a second chosen on the waveform, the transition set, cancelled, refused and
//! heard, with the queue going on after it; the window closed by the add-on, with Esc and opened
//! from Settings → Add-ons; and the setting Crossfade, which leaves albums and bit-perfect
//! playback alone.

use egui::{pos2, Event, Key};
use realhires::addons::{self as a, Status};
use realhires::addonwindow::Control;
use realhires::i18n;
use realhires::settings::Settings;
use std::process::Command;

use crate::addons27::{add_ons_page, addon_command, button, click, has, isolate, run, run_until, settle};
use crate::player::{Page, Player};

/// A tone of 20 seconds as track `n` of `album`.
pub(crate) fn song(dir: &std::path::Path, album: &str, n: usize, title: &str) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{n:02} {title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=20", 300 + 40 * n);
    let mut c = Command::new(realhires::probe::tool("ffmpeg"));
    c.args(["-v", "error", "-y", "-f", "lavfi", "-i", &src]);
    for m in [format!("title={title}"), "artist=Lark".into(), format!("album={album}"), format!("track={n}")] {
        c.args(["-metadata", &m]);
    }
    assert!(c.arg(&out).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// The value of the open window's control `key`, and the sentence that says what happened last.
fn value(p: &Player, key: &str) -> f64 {
    let panel = p.addons.panel.as_ref().expect("the window is open");
    let found = panel.window.controls.iter().find_map(|c| match c {
        Control::Waveform { key: k, value, .. } | Control::Number { key: k, value, .. } if k == key => Some(*value),
        _ => None,
    });
    found.expect("the control")
}

fn says(p: &Player, what: &str) -> bool {
    let Some(panel) = &p.addons.panel else { return false };
    panel.window.controls.iter().any(|c| matches!(c, Control::Text { text, .. } if text.contains(what)))
}

fn chosen(p: &Player) -> Option<String> {
    p.addons.panel.as_ref()?.window.controls.iter().find_map(|c| match c {
        Control::Song { key, song, .. } if key == "next" => song.clone(),
        _ => None,
    })
}

#[test]
fn an_add_on_window_sets_a_transition_and_crossfade_leaves_albums_alone_242() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-decks242-{}", std::process::id()));
    isolate(&tmp);
    let Some(built) = a::test_addons::build(&tmp.join("built")) else { return };
    let music = tmp.join("Music");
    let dawn = song(&music, "Morning", 1, "Dawn");
    let noon = song(&music, "Morning", 2, "Noon");
    let dusk = song(&music, "Evening", 1, "Dusk");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());
    let manifest = a::probe_here(&built["decks"]).unwrap();
    assert!(manifest.window);
    p.addons.list.install(&built["decks"], manifest).unwrap();
    run_until(&ctx, &mut p, "the start", |p| p.addons.list.status("test.decks") == Status::Running);

    // ---- the window from a song's menu, while Dawn plays (paused, so no second passes)
    p.play_list(vec![dawn.clone(), noon.clone()], Some(&dawn), "Songs");
    run_until(&ctx, &mut p, "Dawn playing", |p| p.is_playing());
    p.engine.pause();
    settle(&ctx, &mut p);
    p.go(Page::AllSongs);
    addon_command(&ctx, &mut p, "Dawn", "Open the decks");
    run_until(&ctx, &mut p, "the window", |p| p.addons.panel.is_some());
    let t = settle(&ctx, &mut p);
    for text in ["The decks", "Out", "No song", "Pick", "Fade", "nothing yet", "Go", "Drop", "Shut"] {
        assert!(has(&t, text), "{text:?} is shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    }

    // ---- the song: the player's list with its search box; Esc goes back to the window
    button(&ctx, &mut p, "Pick");
    run(&ctx, &mut p, vec![Event::Text("dus".into())]);
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Back") && has(&t, "Dusk") && !has(&t, "Go"), "the list: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    let esc = || Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
    run(&ctx, &mut p, vec![esc()]);
    assert!(has(&settle(&ctx, &mut p), "Go") && chosen(&p).is_none());
    button(&ctx, &mut p, "Pick");
    run(&ctx, &mut p, vec![Event::Text("dusk lark".into())]);
    button(&ctx, &mut p, "Dusk");
    run_until(&ctx, &mut p, "the song chosen", |p| chosen(p).as_ref() == Some(&dusk));

    // ---- the second: a click on the waveform
    settle(&ctx, &mut p); // (the window has another height than the list had)
    let wave = p.addons.panel.as_ref().unwrap().bench.rects["out"];
    click(&ctx, &mut p, pos2(wave.left() + wave.width() * 0.2, wave.center().y));
    run_until(&ctx, &mut p, "the second", |p| says(p, "changed out"));
    assert!((value(&p, "out") - 4.0).abs() < 0.11, "a fifth of 20 seconds: {}", value(&p, "out"));

    // ---- set, dropped, set again, and heard: Dusk plays, and Noon follows it
    button(&ctx, &mut p, "Go");
    run_until(&ctx, &mut p, "the transition set", |p| says(p, "it is set"));
    assert_eq!(p.transition.as_ref().map(|t| (t.path.clone(), t.addon.as_str())), Some((dusk.clone(), "test.decks")));
    button(&ctx, &mut p, "Drop");
    run_until(&ctx, &mut p, "the transition dropped", |p| says(p, "it is cancelled"));
    assert!(p.transition.is_none());
    button(&ctx, &mut p, "Go");
    run_until(&ctx, &mut p, "the transition set again", |p| says(p, "it is set"));
    p.engine.resume();
    run_until(&ctx, &mut p, "Dusk", |p| p.now.as_ref().is_some_and(|n| n.path == dusk));
    assert!(p.engine.position().unwrap() >= 3.0, "from its third second: {:?}", p.engine.position());
    p.engine.pause();
    run_until(&ctx, &mut p, "the message", |p| says(p, "it is started"));
    let q = p.queue.as_ref().unwrap();
    assert_eq!((q.current(), q.up_next(5)), (Some(dusk.as_str()), vec![noon.clone()]));

    // ---- the add-on still means Dawn, which plays no more: refused with the reason
    button(&ctx, &mut p, "Go");
    run_until(&ctx, &mut p, "the refusal", |p| says(p, "it is refused"));
    assert!(says(&p, a::ANOTHER_SONG) && p.transition.is_none());

    // ---- closed by the add-on; opened in Settings → Add-ons; closed with Esc
    button(&ctx, &mut p, "Shut");
    run_until(&ctx, &mut p, "the window closed", |p| p.addons.panel.is_none());
    add_ons_page(&ctx, &mut p);
    button(&ctx, &mut p, "Open…");
    run_until(&ctx, &mut p, "the window again", |p| p.addons.panel.is_some());
    settle(&ctx, &mut p);
    run(&ctx, &mut p, vec![esc()]);
    assert!(p.addons.panel.is_none());
    // a second already heard is refused; switched off, the add-on's window goes
    assert_eq!(p.set_transition(&dawn, 1.0, 0.0, 1.0, "test.decks"), Err(a::SECOND_PASSED));
    assert_eq!(p.set_transition("/nowhere.flac", 15.0, 0.0, 1.0, "test.decks"), Err(a::NOT_IN_LIBRARY));
    p.open_addon_window("test.decks");
    run_until(&ctx, &mut p, "the window once more", |p| p.addons.panel.is_some());
    p.set_transition(&dawn, 15.0, 0.0, 1.0, "test.decks").unwrap();
    p.addons.list.set_on("test.decks", false);
    settle(&ctx, &mut p);
    assert!(p.addons.panel.is_none() && p.transition.is_none());

    // ---- Crossfade: off at first; not between tracks that follow each other on their album, not
    // with bit-perfect playback; at most half of a song
    p.play_list(vec![dawn.clone(), noon.clone(), dusk.clone()], Some(&dawn), "Songs");
    run_until(&ctx, &mut p, "Dawn again", |p| p.is_playing());
    p.engine.pause();
    assert_eq!(p.blend(&dusk), None, "off unless the user turns it on");
    p.scanner.cfg.crossfade_s = 12.0;
    let half = p.blend(&dusk).expect("another album's song is blended");
    assert!((half.0 - 10.0).abs() < 0.01 && (half.1 - 20.0).abs() < 0.01, "{half:?}");
    assert_eq!(p.blend(&noon), None, "the album flows on");
    p.scanner.cfg.crossfade_s = 2.0;
    assert_eq!(p.blend(&dusk).map(|b| b.0), Some(2.0));
    p.scanner.cfg.bit_perfect = true;
    assert_eq!(p.blend(&dusk), None);
    p.scanner.cfg.bit_perfect = false;
    // heard: Dusk is the song playing before Dawn has ended (its length counted from here)
    p.play_list(vec![dawn.clone(), dusk.clone()], Some(&dawn), "Songs");
    run_until(&ctx, &mut p, "Dawn once more", |p| p.is_playing());
    p.engine.seek(15.0);
    let t0 = std::time::Instant::now();
    run_until(&ctx, &mut p, "Dusk after the blend", |p| p.now.as_ref().is_some_and(|n| n.path == dusk));
    assert!(p.queue.as_ref().unwrap().current() == Some(dusk.as_str()));
    let at = p.engine.position().unwrap();
    assert!(at >= 0.8 || t0.elapsed().as_secs_f64() > 8.0, "it was heard since the blend began, now at {at}");
    p.engine.stop();
}
