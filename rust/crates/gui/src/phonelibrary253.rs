//! 2.53 / Android 1.8.0: a computer's library on the phone (the tests, Rust app only), in the
//! user's words of 2026-12-25: "Like press side bar press network, access x library. Something
//! simple"; headlessly in the window of a phone held upright (412 x 915 points).  The computer is
//! a core `remote::Server` with its `Hub` and a `netshare` server for its songs, on 127.0.0.1.
//!
//! * ☰ → Network → a tap on the computer's row uses its library.  While the computer does not
//!   answer the choice is kept and it is asked again by itself; the line above the pages says so,
//!   and Disconnect there brings the phone's own library back.  A connection made by itself does
//!   not stop the music: it waits, with Open Now.
//! * The computer's page: everything within the phone's width with long names and times, Up Next
//!   from the left; the search box is typed into while the keyboard takes half the window and the
//!   page around it changes; so are the boxes for an address and for a pairing code; a computer
//!   that cannot be reached is told in words, without an address.

use egui::{pos2, vec2, Event, Key, PointerButton, Pos2, Rect};
use realhires::connlib::Data;
use realhires::musiclib::Track;
use realhires::netshare::{self, Library, Titles};
use realhires::playerstate::PlayerState;
use realhires::remote::{self, Command as Cmd, Hub, Link, Offer, Song, Status};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::androidime::{events_of, Typed};
use crate::phonelibrary::Stand;
use crate::player::{Page, Player};

pub(crate) const W: f32 = 412.0;
const H: f32 = 915.0;
/// The window's height while the keyboard is up.
const TYPING: f32 = 540.0;

pub(crate) type Texts = Vec<(String, Rect)>;

pub(crate) fn isolate(tmp: &std::path::Path) {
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
    std::env::set_var(realhires::recap::RECAPS_ENV, tmp.join("recaps.json"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
}

/// The texts of a frame as far as they are seen: each cut to its clip rect.
fn run_high(ctx: &egui::Context, p: &mut Player, height: f32, events: Vec<Event>) -> Texts {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => {
                let seen = t.visual_bounding_rect().intersect(clip);
                if seen.is_positive() {
                    out.push((t.galley.text().to_string(), seen));
                }
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, height))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut v));
    out.drop_without_applying_deltas();
    v
}

pub(crate) fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Texts {
    run_high(ctx, p, H, events)
}

pub(crate) fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&mut Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}: {:?}", run(ctx, p, vec![]).iter().map(|(t, _)| t.clone()).collect::<Vec<_>>());
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(crate) fn settle(ctx: &egui::Context, p: &mut Player) -> Texts {
    for _ in 0..5 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

pub(crate) fn tap(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    run(ctx, p, vec![Event::PointerGone]);
}

pub(crate) fn shows(t: &Texts, s: &str) -> bool {
    t.iter().any(|(x, _)| x.starts_with(s))
}

pub(crate) fn at(t: &Texts, s: &str) -> Rect {
    t.iter().rev().find(|(x, _)| x == s).unwrap_or_else(|| panic!("{s:?} is not shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>())).1
}

pub(crate) fn hit(p: &Player, key: &str) -> Rect {
    p.phone.hit(key).unwrap_or_else(|| panic!("{key} was not drawn: {:?}", p.phone.hits))
}

pub(crate) fn row(p: &Player, key: &str) -> Rect {
    p.phone.home.iter().rev().find(|(k, _)| k == key).unwrap_or_else(|| panic!("{key} was not drawn: {:?}", p.phone.home)).1
}

pub(crate) fn tap_hit(ctx: &egui::Context, p: &mut Player, key: &str) {
    let at = hit(p, key).center();
    tap(ctx, p, at);
}

pub(crate) fn tap_row(ctx: &egui::Context, p: &mut Player, key: &str) {
    let at = row(p, key).center();
    tap(ctx, p, at);
}

pub(crate) fn song(dir: &std::path::Path, n: usize, title: &str, album: &str, seconds: u32) -> Track {
    std::fs::create_dir_all(dir).unwrap();
    let path = realhires::paths::abspath(&dir.join(format!("0{n} {title}.flac")).to_string_lossy());
    let src = format!("sine=frequency={}:sample_rate=8000:duration={seconds}", 300 + 60 * n);
    let meta = [format!("title={title}"), "artist=Desk Band".into(), format!("album={album}"), format!("track={n}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&path);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    Track {
        size: std::fs::metadata(&path).unwrap().len() as i64,
        path,
        title: title.into(),
        artist: "Desk Band".into(),
        album: album.into(),
        track: n as i64,
        duration: seconds as f64,
        codec: "flac".into(),
        sample_rate: 8000,
        bits: 16,
        channels: 1,
        ..Default::default()
    }
}

pub(crate) fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// The computer's paired server, on `port` (0: any).
pub(crate) fn serve(hub: &Arc<Hub>, port: u16, tmp: &std::path::Path) -> remote::Server {
    let t0 = Instant::now();
    loop {
        let config = remote::Config { port, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-remote"), covers: Some(tmp.join("pc-rc")) };
        match remote::Server::start(config, hub.clone()) {
            Ok(s) if port == 0 || s.port == port => return s,
            Ok(s) => drop(s),
            Err(e) => assert!(t0.elapsed() < Duration::from_secs(20), "{e}"),
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "the port {port} is still in use");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Pairs with the computer as the app does.
pub(crate) fn pair(hub: &Hub, server: &remote::Server) -> Link {
    let base = format!("http://127.0.0.1:{}", server.port);
    let (token, name, udn) = remote::pair(&base, &hub.new_code(), "Phone", "phone-id").unwrap();
    Link { name, location: format!("{base}/description.xml"), udn, token, phone: false, key: String::new(), ..Default::default() }
}

pub(crate) fn phone(ctx: &egui::Context, tmp: &std::path::Path) -> (Player, Track) {
    let own = song(&tmp.join("Music"), 1, "My Own", "Mine", 20);
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(ctx, cfg, vec![]);
    // (nothing of these tests searches the real network)
    p.net.search_target = Some(std::net::SocketAddr::from(([127, 0, 0, 1], free_udp_port())));
    p.play_on.target = p.net.search_target;
    run_until(ctx, &mut p, "the phone's library", |p| p.lib.tracks.len() == 1 && !p.library_updating());
    (p, own)
}

#[test]
fn a_computers_library_is_one_tap_away_on_a_phone_253() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phonelib253a-{}", std::process::id()));
    isolate(&tmp);
    let pc_songs: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 3)).collect();
    let media = netshare::Server::start(
        netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-media"), covers: Some(tmp.join("pc-covers")) },
        Library::new(&pc_songs, &[], &Titles::default()),
    )
    .unwrap();
    let mut pc = PlayerState::default();
    pc.set_liked(&pc_songs[0].path, true);
    let hub = Hub::new("Office PC (Universal Music Player)", vec![]);
    hub.set_songs(remote::Songs::new(&pc_songs));
    hub.set_offer(Some(Offer { generation: 1, media_port: media.port, data: Data::of(&pc), history: None, ..Default::default() }));
    let server = serve(&hub, 0, &tmp);
    let port = server.port;
    let link = pair(&hub, &server);
    let location = link.location.clone();
    drop(server); // the computer is off

    let ctx = egui::Context::default();
    let (mut p, own) = phone(&ctx, &tmp);
    p.state.remote_links = vec![link];

    // ---- ☰ → Network: the phone's library with its tick, and the computer's
    settle(&ctx, &mut p);
    tap_hit(&ctx, &mut p, "menu");
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, at(&t, "Network").center());
    let t = settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Network(String::new()));
    assert!(shows(&t, "This phone's library") && shows(&t, "Office PC's library"), "{t:?}");
    let key = format!("library:{location}");
    assert!(row(&p, &key).right() <= W && row(&p, &key).bottom() < H * 0.4, "at the top of the page: {:?}", row(&p, &key));

    // ---- one tap chooses it; while it is off it is asked again by itself, and its name says so
    tap_row(&ctx, &mut p, &key);
    run_until(&ctx, &mut p, "the first attempt", |p| p.connlib.waiting());
    assert_eq!(p.state.connected_library, location, "the choice is kept");
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Can't be reached now. The app keeps trying.") && shows(&t, "Office PC can't be reached on this network."), "{t:?}");
    // (Android 1.9.2: paired without a code, so the box for one is right under it, not behind
    // Add a Computer…, and it keeps what is typed while the computer is asked again)
    assert!(!shows(&t, "Add a Computer…") && shows(&t, "Try Now") && shows(&t, "Connect"), "{t:?}");
    let code = p.phone.hit("link_code").expect("the box for the code");
    assert!(code.top() > row(&p, &key).bottom() && code.bottom() < H * 0.55, "above the keyboard: {code:?}");
    assert!(!t.iter().any(|(s, _)| s.contains("http://") || s.contains("127.0.0.1:")), "no address: {t:?}");
    tap(&ctx, &mut p, code.center());
    type_into(&ctx, &mut p, crate::linkctl::code_id(), "ABCD");
    p.connlib.retry_at = Some(Instant::now());
    let tries = p.connlib.tries();
    run_until(&ctx, &mut p, "another attempt", |p| p.connlib.tries() > tries);
    settle(&ctx, &mut p);
    assert!(p.link.typed == "ABCD" && p.phone.hit("link_code").is_some(), "{:?}", p.link.typed);
    p.link.typed.clear();
    p.go(Page::Home);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Office PC can't be reached") && shows(&t, "Cancel"), "the line above the tabs' pages: {t:?}");
    assert_eq!(p.lib.tracks[0].path, own.path, "the phone's own library is used meanwhile");
    let tries = p.connlib.tries();
    p.connlib.retry_at = Some(Instant::now());
    run_until(&ctx, &mut p, "the second attempt", |p| p.connlib.tries() > tries);

    // ---- the computer is switched on: nothing to tap, and the page stays; while its app still
    //      reads its library it is asked again soon, and not said to share nothing
    let offer = hub.offer();
    hub.set_offer(None);
    hub.set_opening(true);
    let server = serve(&hub, port, &tmp);
    p.connlib.retry_at = Some(Instant::now());
    run_until(&ctx, &mut p, "the app there to have started", |p| p.connlib.error == realhires::connlib::OPENING && p.connlib.waiting());
    assert!(p.connlib.retry_at.is_some_and(|t| t <= Instant::now() + Duration::from_secs(15)));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Connecting to Office PC…"), "{t:?}");
    hub.set_offer(offer);
    hub.set_opening(false);
    p.connlib.retry_at = Some(Instant::now());
    run_until(&ctx, &mut p, "the computer's library", |p| p.connlib.is_connected());
    assert_eq!(p.page, Page::Home);
    assert_eq!(p.lib.tracks.len(), 3);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Office PC's library") && shows(&t, "Disconnect"), "{t:?}");
    // the line stands in every layout of the phone, and nothing on a page opened from a tab
    for name in ["mainstream", "ethical", "skinhead"] {
        let was = p.state.layout.clone();
        p.state.layout = realhires::layout::builtin(name);
        p.go(Page::Home);
        let t = settle(&ctx, &mut p);
        assert!(shows(&t, "Office PC's library"), "{name}: {t:?}");
        assert!(hit(&p, "connected_button").right() <= W, "{name}");
        p.state.layout = was;
    }
    p.go(Page::AllSongs);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Two") && !shows(&t, "Disconnect"), "{t:?}");

    // ---- Disconnect: the phone's own library again; a tap opens the computer's at once
    p.go(Page::Home);
    settle(&ctx, &mut p);
    tap_hit(&ctx, &mut p, "connected_button");
    run_until(&ctx, &mut p, "the phone's library again", |p| p.lib.tracks.len() == 1 && p.lib.tracks[0].path == own.path);
    assert!(p.state.connected_library.is_empty() && p.connlib.connected.is_none());
    p.go(Page::Network(String::new()));
    settle(&ctx, &mut p);
    assert_eq!(p.library_stand(&location), Stand::Other);
    tap_row(&ctx, &mut p, &key);
    run_until(&ctx, &mut p, "the library in use", |p| p.connlib.is_connected());
    assert_eq!(p.page, Page::Library, "the library chosen is opened");
    p.go(Page::Network(String::new()));
    settle(&ctx, &mut p);
    tap_row(&ctx, &mut p, "library:own");
    run_until(&ctx, &mut p, "the phone's library", |p| p.connlib.connected.is_none() && p.lib.tracks.len() == 1 && p.lib.tracks[0].path == own.path);

    // ---- a connection made by itself does not stop the music
    p.play_list(vec![own.path.clone()], None, "Mine");
    run_until(&ctx, &mut p, "the phone's song", |p| p.is_playing());
    p.state.connected_library = location.clone();
    p.connlib.retry_at = Some(Instant::now());
    run_until(&ctx, &mut p, "the library to wait", |p| p.connlib.ready_at().is_some());
    p.go(Page::Home);
    let t = settle(&ctx, &mut p);
    assert!(p.is_playing() && p.lib.tracks.len() == 1, "the song plays on");
    assert!(shows(&t, "Office PC's library is ready") && shows(&t, "Open Now"), "{t:?}");
    tap_hit(&ctx, &mut p, "connected_button");
    run_until(&ctx, &mut p, "Open Now", |p| p.connlib.is_connected() && p.lib.tracks.len() == 3);
    assert!(!p.is_playing());

    // ---- a pairing removed on the computer: it says so, and does not ask for ever
    p.disconnect_library();
    hub.forget("phone-id");
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the refusal", |p| !p.connlib.error.is_empty());
    assert!(!p.connlib.waiting());
    p.go(Page::Network(String::new()));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Office PC no longer accepts this phone. Pair them again."), "{t:?}");
    tap(&ctx, &mut p, at(&t, "Pair Again…").center());
    run_until(&ctx, &mut p, "the page to pair on", |p| p.remote_link(&location).is_none());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "123456"), "the box for the new code: {t:?}");
    drop(server);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Types `text` as the phone's keyboard does while it takes the lower part of the window, and
/// checks that the box `id` has it and is seen above the keyboard.
pub(crate) fn type_into(ctx: &egui::Context, p: &mut Player, id: egui::Id, text: &str) -> Texts {
    for _ in 0..12 {
        run_high(ctx, p, TYPING, vec![]);
    }
    assert!(ctx.memory(|m| m.has_focus(id)), "the box has the keyboard");
    let half = text.len() / 2;
    run_high(ctx, p, TYPING, events_of(Typed::Preedit(text[..half].into())));
    run_high(ctx, p, TYPING, events_of(Typed::Preedit(text.into())));
    run_high(ctx, p, TYPING, events_of(Typed::Commit(text.into())));
    let mut t = vec![];
    for _ in 0..8 {
        t = run_high(ctx, p, TYPING, vec![]);
    }
    let seen = at(&t, text);
    assert!(seen.top() > 40.0 && seen.bottom() < TYPING - 40.0, "{text:?} is seen above the keyboard: {seen:?}");
    t
}

#[test]
fn a_computers_page_fits_a_phone_and_is_typed_into_253() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phonelib253b-{}", std::process::id()));
    isolate(&tmp);
    let long = "A Song Whose Name Is Much Longer Than The Screen Of Any Phone Is Wide (2026 Remaster)";
    let pc_songs: Vec<Track> = (1..=9)
        .map(|n| Track {
            path: format!("/music/{n}.flac"),
            title: if n % 2 == 1 { format!("{n} {long}") } else { format!("Short {n}") },
            artist: "The Band With The Long Name And Its Orchestra".into(),
            album: "An Album".into(),
            duration: 200.0 + n as f64,
            ..Default::default()
        })
        .collect();
    let hub = Hub::new("Office PC (Universal Music Player)", vec![]);
    hub.set_songs(remote::Songs::new(&pc_songs));
    let status = Status {
        name: "Office PC (Universal Music Player)".into(),
        song: Some(Song::of(&pc_songs[0])),
        playing: true,
        position: 65.0,
        volume: 0.5,
        volume_fixed: true,
        up_next: pc_songs[1..].iter().map(Song::of).collect(),
        up_next_count: 40,
        addons: vec![],
    };
    hub.set_status(status.clone());
    let server = serve(&hub, 0, &tmp);
    let link = pair(&hub, &server);
    let location = link.location.clone();
    let ctx = egui::Context::default();
    let (mut p, _) = phone(&ctx, &tmp);
    p.state.remote_links = vec![link];

    // ---- everything within the screen, with and without the volume
    p.go(Page::Network(crate::remotectl::remote_key(&location)));
    for fixed in [true, false] {
        hub.set_status(Status { volume_fixed: fixed, ..status.clone() });
        run_until(&ctx, &mut p, "what it plays", |p| p.remote_view(&location).status.as_ref().is_some_and(|(s, _)| s.volume_fixed == fixed));
        let t = settle(&ctx, &mut p);
        let wide: Vec<_> = t.iter().filter(|(s, r)| !s.trim().is_empty() && (r.right() > W - 6.0 || r.left() < 6.0)).collect();
        assert!(wide.is_empty(), "cut off at the edge: {wide:?}");
        assert!(shows(&t, "Office PC") && !t.iter().any(|(s, _)| s.contains("(Universal Music Player)")), "{t:?}");
        assert!(!t.iter().any(|(s, _)| s.contains("this computer") || s.contains("This computer")), "a phone is no computer: {t:?}");
        let seek = hit(&p, "remote_seek");
        assert!(seek.left() >= 6.0 && seek.right() <= W - 6.0 && seek.width() > W * 0.8, "{seek:?}");
        assert_eq!(shows(&t, "Office PC plays bit-perfect"), fixed, "{t:?}");
        assert_eq!(p.phone.hit("remote_volume").is_some(), !fixed);
    }
    // Up Next from the left, its times inside
    let t = run_high(&ctx, &mut p, 1600.0, vec![]);
    let t = if shows(&t, "Short 2") { run_high(&ctx, &mut p, 1600.0, vec![]) } else { t };
    let (a, b) = (at(&t, "Short 2"), at(&t, "Short 4"));
    assert!(a.left() < 30.0 && (a.left() - b.left()).abs() < 1.0, "{a:?} {b:?}");
    assert!(at(&t, "3:22").right() < W - 40.0, "its time beside the cross: {:?}", at(&t, "3:22"));

    // ---- the search box: typed into over the keyboard, also while the page above it changes
    settle(&ctx, &mut p);
    let query = crate::remotepage::query_id(&location);
    // (as low on the screen as it was on the user's phone)
    tap_hit(&ctx, &mut p, "remote_query");
    type_into(&ctx, &mut p, query, "Short");
    assert_eq!(p.remote_view(&location).query, "Short");
    hub.set_status(Status { song: None, playing: false, up_next: vec![], up_next_count: 0, ..status.clone() });
    let t0 = Instant::now();
    while p.remote_view(&location).status.as_ref().is_none_or(|(s, _)| s.song.is_some()) {
        assert!(t0.elapsed() < Duration::from_secs(60));
        run_high(&ctx, &mut p, TYPING, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    run_high(&ctx, &mut p, TYPING, vec![]);
    assert!(ctx.memory(|m| m.has_focus(query)), "the page changed above the box, which keeps the keyboard");
    run_high(&ctx, &mut p, TYPING, events_of(Typed::Commit(" 4".into())));
    assert_eq!(p.remote_view(&location).query, "Short 4");
    let enter = |pressed| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
    run_high(&ctx, &mut p, TYPING, vec![enter(true), enter(false)]);
    run_until(&ctx, &mut p, "the song found", |p| matches!(&p.remote_view(&location).found, Some(Ok(f)) if f.songs.len() == 1));
    let t = settle(&ctx, &mut p);
    let found = t.iter().filter(|(s, _)| s == "Short 4").map(|(_, r)| *r).max_by(|a, b| a.top().total_cmp(&b.top())).unwrap();
    hub.take_commands();
    tap(&ctx, &mut p, found.center());
    let t0 = Instant::now();
    loop {
        let got = hub.take_commands();
        if got.iter().any(|c| matches!(c, Cmd::Play { codes, start: 0, .. } if codes.len() == 1)) {
            break;
        }
        assert!(got.is_empty() && t0.elapsed() < Duration::from_secs(30), "{got:?}");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }

    // ---- it goes off: said in words
    drop(server);
    run_until(&ctx, &mut p, "no answer", |p| !p.remote_view(&location).error.is_empty());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Office PC can't be reached. Check that it is on"), "{t:?}");
    assert!(!t.iter().any(|(s, _)| s.contains("http") || s.contains("Connect error")), "{t:?}");

    // ---- the box for an address, and the one for a pairing code
    p.go(Page::Network(String::new()));
    for link in ["Add a Computer…", "Use its address instead…"] {
        let t = settle(&ctx, &mut p);
        tap(&ctx, &mut p, at(&t, link).center());
    }
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, at(&t, "192.168.1.5").center());
    type_into(&ctx, &mut p, crate::netpage::address_id(), "10.0.0.7");
    assert_eq!(p.net.typed, "10.0.0.7");
    p.remote_forget(&location);
    p.go(Page::Network(crate::remotectl::remote_key(&location)));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "To use Office PC's library and play songs on it from this phone") || shows(&t, "To use 127.0.0.1's library and play songs on it from this phone"), "{t:?}");
    tap(&ctx, &mut p, at(&t, "123456").center());
    type_into(&ctx, &mut p, crate::remotepage::code_id(&location), "424242");
    assert_eq!(p.remote_view(&location).code, "424242");
    let _ = std::fs::remove_dir_all(&tmp);
}
