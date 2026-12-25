//! 2.13 (issue #13 item 10, second batch) in the egui player (the test; Rust app only),
//! headlessly in a 1024 x 768 window like the CI runners' screens.  The network player is a
//! `netplay::FakePlayer` on 127.0.0.1 that takes FLAC and MP3; the player's search goes to
//! its SSDP port instead of the multicast group.
//!
//! The playback bar's Play On button finds it and lists it under This Computer; chosen, the
//! album plays there: each song is fetched from the app's media server by a code (never its
//! path), the player is told to play, pause, go on, seek and set its volume, the LCD follows
//! its position, the next song follows when one ends there, and a song it does not take (an
//! AIFF file) is sent as FLAC.  Playback info names it.  This Computer plays the song on
//! here, and a player that stops answering is given up with a sentence.

use egui::{pos2, vec2, Event, Pos2, Rect};
use realhires::netplay::FakePlayer;
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate, upnp};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::Player;

const W: f32 = 1024.0;
const H: f32 = 768.0;

fn isolate(tmp: &std::path::Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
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

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..5 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) -> Vec<(String, Rect)> {
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)])
}

fn song(dir: &std::path::Path, n: usize, title: &str, ext: &str) -> String {
    let path = realhires::paths::abspath(&dir.join(format!("0{n} {title}.{ext}")).to_string_lossy());
    let src = format!("sine=frequency={}:sample_rate=8000:duration=1.5", 300 + 60 * n);
    let meta = [format!("title={title}"), "artist=Road Band".into(), "album=Road Album".into(), format!("track={n}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&path);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    path
}

#[test]
fn songs_play_on_a_network_player_213() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-playon213-{}", std::process::id()));
    isolate(&tmp);
    let album = tmp.join("Music").join("Road Album");
    std::fs::create_dir_all(&album).unwrap();
    let songs = [song(&album, 1, "One", "flac"), song(&album, 2, "Two", "flac"), song(&album, 3, "Three", "aiff")];
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());
    let fake = FakePlayer::start("Living Room", "http-get:*:audio/x-flac:*,http-get:*:audio/mpeg:*");
    p.play_on.target = Some(fake.ssdp);
    p.play_on.covers = Some(tmp.join("play-on-covers"));

    // ---- the playback bar's Play On button finds it and lists it under This Computer
    settle(&ctx, &mut p);
    let button = p.play_on.button.expect("the Play On button in the playback bar");
    assert!(button.top() < 80.0 && button.right() <= W, "{button:?}");
    click(&ctx, &mut p, button.center());
    run_until(&ctx, &mut p, "the search", |p| p.play_on.searched && !p.play_on.searching);
    assert_eq!(p.play_on.players.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Living Room"]);
    let texts = settle(&ctx, &mut p);
    let at = |texts: &[(String, Rect)], t: &str| texts.iter().find(|(s, _)| s == t).map(|(_, r)| *r);
    for t in ["Play On", "This Computer", "Look Again"] {
        assert!(at(&texts, t).is_some(), "{t} in the menu");
    }
    // 2.15 (the user's report): Look Again keeps the menu open, and the players are listed again
    let again = at(&texts, "Look Again").unwrap();
    click(&ctx, &mut p, again.center());
    run_until(&ctx, &mut p, "the second search", |p| p.play_on.searched && !p.play_on.searching);
    let texts = settle(&ctx, &mut p);
    for t in ["Play On", "This Computer", "Look Again", "Living Room · Fake Speaker"] {
        assert!(at(&texts, t).is_some(), "{t} in the menu after Look Again");
    }
    let row = at(&texts, "Living Room · Fake Speaker").expect("the player in the menu");
    click(&ctx, &mut p, row.center());
    run(&ctx, &mut p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
    assert_eq!(p.playing_on().as_deref(), Some("Living Room"));
    assert!(p.engine.info().is_some_and(|i| i.device == "Living Room (network player)"), "Playback info names it");

    // ---- the album plays there, fetched by a code from the app's media server
    p.play_list(songs.to_vec(), None, "Road Album");
    let t0 = Instant::now();
    while !fake.state().actions.iter().any(|a| a == "Play") {
        assert!(t0.elapsed() < Duration::from_secs(30), "the player was told to play: {:?}", fake.state().actions);
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    let first = fake.state();
    assert!(first.uri.starts_with("http://127.0.0.1:") && first.uri.contains("/media/") && first.uri.ends_with(".flac"), "{}", first.uri);
    assert!(!first.uri.contains("One") && !first.uri.contains("Road"), "no path or name in the address: {}", first.uri);
    assert!(first.fetched.get(&first.uri).copied().unwrap_or(0) > 1000, "the player read the song");
    assert!(upnp::parse_didl(&first.metadata).unwrap()[0].title == "One", "it is told the song's tags");
    // the media server serves only the songs sent
    let base = first.uri.split("/media/").next().unwrap().to_string();
    assert!(realhires::upnp::describe(&format!("{base}/description.xml")).is_err(), "no description, nothing to browse");
    run_until(&ctx, &mut p, "the player to start", |p| p.is_playing() && p.engine.position().unwrap_or(0.0) > 0.2);

    // ---- its volume, pause, go on and seek
    p.set_volume(0.5);
    run_until(&ctx, &mut p, "the volume", |_| fake.state().volume == 50);
    p.toggle_play();
    run_until(&ctx, &mut p, "the pause", |_| fake.state().state == "PAUSED_PLAYBACK");
    assert!(!p.is_playing());
    p.toggle_play();
    run_until(&ctx, &mut p, "playing on", |_| fake.state().state == "PLAYING");
    p.seek(0.0);
    run_until(&ctx, &mut p, "the seek", |_| fake.state().actions.iter().any(|a| a == "Seek 0:00:00"));

    // ---- the next songs follow there; the AIFF song goes as FLAC
    run_until(&ctx, &mut p, "the second song", |p| p.now.as_ref().is_some_and(|n| n.path == songs[1]) && fake.state().uri != first.uri);
    let t0 = Instant::now();
    while !(p.now.as_ref().is_some_and(|n| n.path == songs[2]) && fake.state().state == "PLAYING") {
        assert!(t0.elapsed() < Duration::from_secs(40), "the third song: {:?}", fake.state().actions);
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    let third = fake.state();
    assert!(third.uri.ends_with(".flac") && third.fetched.get(&third.uri).copied().unwrap_or(0) > 1000, "sent as FLAC: {}", third.uri);
    assert_eq!(upnp::parse_didl(&third.metadata).unwrap()[0].mime, "audio/flac");
    run_until(&ctx, &mut p, "the album to end", |p| !p.is_playing());

    // ---- This Computer: the song goes on here, the player is stopped
    p.play_list(songs.to_vec(), None, "Road Album");
    run_until(&ctx, &mut p, "the player to start again", |p| p.is_playing() && p.engine.position().unwrap_or(0.0) > 0.2);
    p.set_play_on(None);
    assert!(p.playing_on().is_none() && p.engine.remote().is_none());
    run_until(&ctx, &mut p, "the player to stop", |_| fake.state().state == "STOPPED");
    run_until(&ctx, &mut p, "the song here", |p| p.is_playing() && p.now.as_ref().is_some_and(|n| n.path == songs[0]));
    assert!(p.engine.info().is_none_or(|i| !i.device.contains("network player")));

    // ---- a player that stops answering is given up with a sentence
    let row_player = p.play_on.players[0].clone();
    p.set_play_on(Some(crate::playon::Target::Player(row_player)));
    run_until(&ctx, &mut p, "playing there again", |_| fake.state().state == "PLAYING");
    drop(fake);
    let t0 = Instant::now();
    while p.playing_on().is_some() {
        assert!(t0.elapsed() < Duration::from_secs(40), "the player was given up");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    let message = p.message.as_ref().map(|m| m.0.clone()).unwrap_or_default();
    assert!(message.starts_with("The network player Living Room no longer answers"), "{message}");
    let _ = std::fs::remove_dir_all(&tmp);
}
