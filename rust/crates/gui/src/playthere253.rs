//! 2.53: Play On a paired computer (the tests, Rust app only), as the user asked on 2026-12-25:
//! "I want to play songs on my pc via apk"; headlessly in a 1024 x 768 window like the CI
//! runners' screens.  Everything runs on 127.0.0.1.
//!
//! * This side (the phone; `playthere.rs`): the Play On menu lists the paired computer under
//!   This Computer.  Chosen, it is sent the song and those that follow by codes, never paths;
//!   what it plays, its position and volume are followed here, and pause, volume and seek go to
//!   it.  When something else is played there, or it no longer answers, the song is here again,
//!   paused where it was.
//! * The computer's side (`playhere.rs`): the songs sent play one after the other, its own copy
//!   of a song it has and the others from the phone, whose plays it does not count; the report
//!   says which plays; once the user plays something there, the session is over.

use egui::{pos2, vec2, Event, Pos2, Rect};
use realhires::musiclib::Track;
use realhires::playthere::{Doing, Item, Order, Received, Report, Request, Trouble};
use realhires::remote::{self, Hub, Link};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, netshare, playerstate};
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
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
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

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, mut done: impl FnMut(&mut Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)]);
}

fn song(dir: &std::path::Path, n: usize, title: &str, seconds: f64) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let path = realhires::paths::abspath(&dir.join(format!("0{n} {title}.flac")).to_string_lossy());
    let src = format!("sine=frequency={}:sample_rate=8000:duration={seconds}", 300 + 60 * n);
    let meta = [format!("title={title}"), "artist=Road Band".into(), "album=Road Album".into(), format!("track={n}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&path);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    path
}

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn player(ctx: &egui::Context, music: &std::path::Path, songs: usize, change: impl Fn(&mut Settings)) -> Player {
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    cfg.theme = "Light".into();
    change(&mut cfg);
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(ctx, cfg, vec![]);
    p.net.search_target = Some(std::net::SocketAddr::from(([127, 0, 0, 1], free_udp_port())));
    p.play_on.target = p.net.search_target;
    run_until(ctx, &mut p, "the library", |p| p.lib.tracks.len() == songs && !p.library_updating());
    p
}

fn here(p: &Player) -> String {
    p.now.as_ref().map(|n| n.path.clone()).unwrap_or_default()
}

/// The orders the computer received, until one is `wanted`.
fn order_until(ctx: &egui::Context, p: &mut Player, hub: &Hub, what: &str, wanted: impl Fn(&Order) -> bool) -> Received {
    let mut got = vec![];
    let t0 = Instant::now();
    loop {
        got.extend(hub.take_play_on());
        if let Some(i) = got.iter().position(|r| wanted(&r.request.order)) {
            return got.swap_remove(i);
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}: {got:?}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn songs_play_on_a_paired_computer_253() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-playthere253a-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let songs: Vec<String> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&music, i + 1, t, 6.0)).collect();
    // the computer, which has the second song too
    let hub = Hub::new("Office PC (Universal Music Player)", vec![]);
    hub.set_songs(remote::Songs::new(&[Track { path: "/pc/two.flac".into(), title: "Two".into(), artist: "Road Band".into(), album: "Road Album".into(), track: 2, duration: 6.0, ..Default::default() }]));
    let server = remote::Server::start(
        remote::Config { port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-remote"), covers: Some(tmp.join("pc-rc")) },
        hub.clone(),
    )
    .unwrap();
    let base = format!("http://127.0.0.1:{}", server.port);
    let (token, name, udn) = remote::pair(&base, &hub.new_code(), "Phone", "phone-id").unwrap();
    hub.set_report(Report { volume: 0.4, ..Default::default() });
    let ctx = egui::Context::default();
    let mut p = player(&ctx, &music, 3, |_| {});
    p.play_on.covers = Some(tmp.join("play-on-covers"));
    p.state.remote_links = vec![Link { name, location: format!("{base}/description.xml"), udn, token, phone: false, key: String::new(), ..Default::default() }];

    // ---- in the Play On menu, under This Computer
    settle(&ctx, &mut p);
    let button = p.play_on.button.expect("the Play On button in the playback bar");
    click(&ctx, &mut p, button.center());
    let texts = settle(&ctx, &mut p);
    let at = |t: &str| texts.iter().find(|(s, _)| s == t).map(|(_, r)| *r).unwrap_or_else(|| panic!("{t} in the menu: {texts:?}"));
    assert!(at("Office PC").top() > at("This Computer").top());
    let row = at("Office PC").center();
    click(&ctx, &mut p, row);
    run(&ctx, &mut p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
    assert_eq!(p.playing_on().as_deref(), Some("Office PC"));

    // ---- the album goes there: the song, then those that follow; no path is told
    p.play_list(songs.clone(), None, "Road Album");
    let load = order_until(&ctx, &mut p, &hub, "the song", |o| matches!(o, Order::Load { .. }));
    let Order::Load { items, at, paused } = &load.request.order else { unreachable!() };
    assert!(*at == 0.0 && !*paused && load.from == "Phone");
    let mut sent = load.songs.clone();
    if items.len() < 3 {
        let next = order_until(&ctx, &mut p, &hub, "the songs that follow", |o| matches!(o, Order::Next { items, .. } if items.len() == 2));
        sent.extend(next.songs);
    }
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert!(sent[0].1.starts_with("http://127.0.0.1:") && sent[2].1.starts_with("http://127.0.0.1:"), "fetched from here: {sent:?}");
    assert_eq!(sent[1].1, "/pc/two.flac", "the computer plays its own copy of a song it has");
    assert_eq!(sent[0].2.as_ref().unwrap().0.title, "One");
    let told = load.request.to_json();
    assert!(!told.contains(&music.to_string_lossy().replace('\\', "\\\\")), "{told}");
    let session = load.request.session.clone();

    // ---- it says what it does, and the app here goes along
    let seq = std::cell::Cell::new(100);
    let says = |doing, id, position| {
        hub.set_report(Report { session: session.clone(), seq: seq.get(), doing, id, position, trouble: String::new(), volume: 0.4, volume_fixed: false });
    };
    says(Doing::Playing, sent[0].0, 1.0);
    run_until(&ctx, &mut p, "the song there", |p| p.is_playing() && p.engine.position().unwrap_or(0.0) >= 1.0);
    assert!(p.engine.info().is_some_and(|i| i.device == "Office PC (paired computer)"), "{:?}", p.engine.info().map(|i| i.device));
    says(Doing::Playing, sent[1].0, 0.5);
    run_until(&ctx, &mut p, "the second song", |p| here(p) == songs[1]);
    assert!(p.is_playing());

    // ---- pause, volume and seek are orders
    p.toggle_play();
    order_until(&ctx, &mut p, &hub, "the pause", |o| *o == Order::Pause);
    says(Doing::Paused, sent[1].0, 2.0);
    run_until(&ctx, &mut p, "paused there", |p| !p.is_playing() && p.engine.position().unwrap_or(0.0) >= 2.0);
    let own_volume = p.state.volume;
    p.set_volume(0.7);
    order_until(&ctx, &mut p, &hub, "the volume", |o| matches!(o, Order::Volume(v) if (*v - 0.7).abs() < 0.01));
    assert_eq!(p.state.volume, own_volume, "this app keeps its own volume");
    p.seek(3.0);
    order_until(&ctx, &mut p, &hub, "the seek", |o| matches!(o, Order::Seek(s) if (*s - 3.0).abs() < 0.01));

    // ---- something else is played there: the song is here again, paused where it was
    says(Doing::Paused, sent[1].0, 3.0);
    run_until(&ctx, &mut p, "the position", |p| p.engine.position().is_some_and(|x| (x - 3.0).abs() < 0.3));
    hub.set_report(Report { volume: 0.4, ..Default::default() });
    run_until(&ctx, &mut p, "the end of the session", |p| p.playing_on().is_none());
    let message = p.message.as_ref().map(|m| m.0.clone()).unwrap_or_default();
    assert_eq!(message, "Something else is played on the computer Office PC now, so the songs play here again.");
    settle(&ctx, &mut p);
    assert_eq!(here(&p), songs[1]);
    assert!(!p.is_playing(), "not suddenly from this device");
    assert!(p.engine.position().is_some_and(|x| (x - 3.0).abs() < 0.5), "{:?}", p.engine.position());

    // ---- to the computer again: from where it is, paused; then the app there is closed
    hub.take_play_on();
    let to = p.computers().remove(0);
    p.set_play_on(Some(crate::playon::Target::Computer(to)));
    let load = order_until(&ctx, &mut p, &hub, "the song again", |o| matches!(o, Order::Load { .. }));
    let Order::Load { at, paused, .. } = &load.request.order else { unreachable!() };
    assert!(*paused && (*at - 3.0).abs() < 0.5, "{at}");
    assert_ne!(load.request.session, session, "a session of its own");
    drop(server);
    run_until(&ctx, &mut p, "the computer to be given up", |p| p.playing_on().is_none());
    let message = p.message.as_ref().map(|m| m.0.clone()).unwrap_or_default();
    assert_eq!(message, "The computer Office PC no longer answers, so the songs play here again.");
    settle(&ctx, &mut p);
    assert!(here(&p) == songs[1] && !p.is_playing());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_paired_phones_songs_play_here_253() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-playthere253b-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let own: Vec<String> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&music, i + 1, t, 4.0)).collect();
    let theirs = song(&tmp.join("Phone"), 3, "Three", 4.0);
    let ctx = egui::Context::default();
    let mut p = player(&ctx, &music, 2, |c| c.remote_control = true);
    run_until(&ctx, &mut p, "the paired server and its songs", |p| p.remote.server.is_some() && p.remote.songs_gen.is_some());
    let hub = p.remote.hub.clone().unwrap();
    let base = format!("http://127.0.0.1:{}", p.remote.server.as_ref().unwrap().port);
    let (token, _, _) = remote::pair(&base, &hub.new_code(), "Phone", "phone-id").unwrap();
    let media = netshare::Server::media_only(Some(tmp.join("phone-covers"))).unwrap();
    let (at, art) = media.offer(&theirs);
    let start = format!("http://127.0.0.1:{}", media.port);
    let own_item = |id, i: usize| Item { id, code: netshare::song_hash(&own[i]), ..Default::default() };
    let sent = Item {
        id: 2,
        url: format!("{start}{at}"),
        art: format!("{start}{art}"),
        file: "03 Three.flac".into(),
        track: Track { title: "Three".into(), artist: "Road Band".into(), duration: 4.0, ..Default::default() },
        ..Default::default()
    };
    let ask = |seq, order| remote::play_on(&base, &token, &Request { session: "s1".into(), seq, order });
    let report = || remote::play_on_report(&base, &token).unwrap();

    // ---- a song of its own, then one of the phone's
    ask(1, Order::Load { items: vec![own_item(1, 0), sent], at: 1.0, paused: false }).unwrap();
    run_until(&ctx, &mut p, "the first song", |p| p.is_playing() && here(p) == own[0]);
    run_until(&ctx, &mut p, "its report", |_| {
        let r = report();
        r.session == "s1" && r.seq == 1 && r.id == 1 && r.doing == Doing::Playing && r.position >= 1.0
    });
    ask(2, Order::Pause).unwrap();
    run_until(&ctx, &mut p, "the pause", |p| !p.is_playing() && report().doing == Doing::Paused);
    ask(3, Order::Volume(0.3)).unwrap();
    run_until(&ctx, &mut p, "the volume", |p| (p.state.volume - 0.3).abs() < 0.01);
    ask(4, Order::Resume).unwrap();
    run_until(&ctx, &mut p, "the phone's song", |p| p.is_playing() && here(p).starts_with(&start) && report().id == 2);
    assert_eq!(p.lib.track(&here(&p)).map(|t| t.title.clone()).unwrap_or_default(), "Three", "it has its name here");
    // what follows changes while it plays
    ask(5, Order::Next { after: 2, items: vec![own_item(3, 1)] }).unwrap();
    ask(6, Order::Seek(3.0)).unwrap();
    run_until(&ctx, &mut p, "the song that follows now", |p| here(p) == own[1] && report().id == 3);
    assert!(p.history.as_ref().unwrap().plays(0.0, None).is_empty(), "the phone counts the plays");

    // ---- the user plays something here: the phone hears that its session is over
    p.play_list(vec![own[0].clone()], None, "Road Album");
    run_until(&ctx, &mut p, "the end of the session", |_| report().session.is_empty());
    ask(7, Order::Pause).unwrap();
    for _ in 0..20 {
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(p.is_playing() && here(&p) == own[0], "an order of a session that is over changes nothing");

    // ---- only for a paired phone, and only while this player may be controlled
    let stranger = remote::play_on(&base, &"0".repeat(64), &Request { session: "s2".into(), seq: 1, order: Order::Stop });
    assert!(matches!(&stranger, Err(Trouble::Refused(why)) if why == remote::NOT_PAIRED), "{stranger:?}");
    hub.set_control(false);
    let refused = ask(8, Order::Load { items: vec![own_item(1, 0)], at: 0.0, paused: false });
    assert!(matches!(&refused, Err(Trouble::Refused(why)) if why == remote::NOT_CONTROLLED), "{refused:?}");
    let _ = std::fs::remove_dir_all(&tmp);
}
