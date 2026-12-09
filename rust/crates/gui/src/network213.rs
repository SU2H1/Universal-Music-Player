//! 2.13 (issue #13 item 10, first batch) in the egui player (the tests; Rust app only),
//! headlessly in a 1024 x 768 window like the CI runners' screens.  Everything runs on
//! 127.0.0.1: the "other computer" is a `netshare::Server` with its own songs, and the
//! player's searches go to its SSDP port instead of the multicast group.
//!
//! * The Network page: a search that finds nothing says what to do; a computer added by its
//!   address is listed with its name; its folders are browsed (Albums → an album → its
//!   songs) and its songs play from their address, one after the other, shown with their
//!   tags, but kept out of this library's history, likes and last song.
//! * Sharing: with Share my library on, the player's own library is served (named as the
//!   setting says), Settings → Network says so, and turning it off stops the server.

use egui::{pos2, vec2, Event, Pos2, Rect};
use realhires::musiclib::Track;
use realhires::netshare::{self, Config, Library, Titles};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate, upnp};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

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

/// Frames until `text` is drawn (below the playback bar); where it is.
fn wait_text(ctx: &egui::Context, p: &mut Player, text: &str) -> Rect {
    let t0 = Instant::now();
    loop {
        let texts = run(ctx, p, vec![]);
        // the page's own text: below the playback bar, right of the sidebar
        if let Some((_, r)) = texts.iter().rev().find(|(t, r)| t == text && r.top() > 70.0 && r.bottom() < H && r.left() > 240.0) {
            return *r;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "{text:?} never shown: {:?}", texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
}

fn song(dir: &std::path::Path, n: usize, title: &str, album: &str) -> Track {
    let path = realhires::paths::abspath(&dir.join(format!("0{n} {title}.flac")).to_string_lossy());
    let src = format!("sine=frequency={}:sample_rate=8000:duration=1.5", 300 + 60 * n);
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
        duration: 1.5,
        codec: "flac".into(),
        sample_rate: 8000,
        bits: 16,
        channels: 1,
        ..Default::default()
    }
}

fn free_udp_port() -> u16 {
    std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[test]
fn another_computers_library_is_found_browsed_and_played_213() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-network213-{}", std::process::id()));
    isolate(&tmp);
    // the other computer: three songs of one album, shared
    let pc_dir = tmp.join("PC").join("Desk Album");
    std::fs::create_dir_all(&pc_dir).unwrap();
    let pc_songs: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&pc_dir, i + 1, t, "Desk Album")).collect();
    let pc_ssdp = free_udp_port();
    let pc = netshare::Server::start(
        Config {
            name: "Office PC (Universal Music Player)".into(),
            port: 0,
            ssdp_port: pc_ssdp,
            announce: false,
            udn: netshare::udn_for("office-pc"),
            covers: Some(tmp.join("pc-covers")),
        },
        Library::new(&pc_songs, &[], &Titles::default()),
    )
    .unwrap();
    // this computer: one song of its own
    let mine = tmp.join("Music").join("Mine");
    std::fs::create_dir_all(&mine).unwrap();
    song(&mine, 1, "My Own", "Mine");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.library_updating());

    // ---- the Network page, reachable from the Library page; a search that finds nothing
    p.net.search_target = Some(std::net::SocketAddr::from(([127, 0, 0, 1], free_udp_port())));
    assert!(p.library_entries().iter().any(|e| e.page == Page::Network(String::new())), "the Library page has Network");
    p.go(Page::Network(String::new()));
    run_until(&ctx, &mut p, "the first search", |p| p.net.searched && !p.net.searching);
    let texts = settle(&ctx, &mut p);
    let has = |texts: &[(String, Rect)], t: &str| texts.iter().any(|(s, _)| s.starts_with(t));
    assert!(has(&texts, "No music was found on the network."), "what to do when nothing is found");
    assert!(has(&texts, "Your library is not shared."));

    // ---- added by its address: listed with its name
    p.net.typed = format!("127.0.0.1:{}", pc.port);
    p.net_add_typed();
    let location = format!("http://127.0.0.1:{}/description.xml", pc.port);
    assert_eq!(p.state.network_places, [location.clone()]);
    run_until(&ctx, &mut p, "the added computer", |p| p.net.devices.len() == 1);
    let row = wait_text(&ctx, &mut p, "Office PC (Universal Music Player)");
    assert!(has(&settle(&ctx, &mut p), "Universal Music Player · 127.0.0.1"));
    p.net.typed = "office".into();
    p.net_add_typed();
    assert!(p.net.typed_error.starts_with("Type the other computer's address"), "a name is not an address");
    assert_eq!(p.state.network_places.len(), 1);
    p.net.typed.clear();
    p.net.typed_error.clear();

    // ---- its folders: Albums → the album → its songs, in order
    click(&ctx, &mut p, row.center());
    assert_eq!(p.page, Page::Network(crate::netpage::page_key(&location, "0", "Office PC (Universal Music Player)")));
    let albums = wait_text(&ctx, &mut p, "Albums");
    for t in ["Artists", "Genres", "Playlists", "All Songs"] {
        wait_text(&ctx, &mut p, t);
    }
    click(&ctx, &mut p, albums.center());
    let album = wait_text(&ctx, &mut p, "Desk Album");
    click(&ctx, &mut p, album.center());
    let mut tops = vec![];
    for t in ["One", "Two", "Three"] {
        tops.push(wait_text(&ctx, &mut p, t).top());
    }
    assert!(tops.windows(2).all(|w| w[0] < w[1]), "in track order: {tops:?}");
    assert!(has(&settle(&ctx, &mut p), "3 songs"));
    let urls: Vec<String> = match p.net.lists.values().find(|l| matches!(l, crate::netpage::Listing::Ready { songs, .. } if songs.len() == 3)) {
        Some(crate::netpage::Listing::Ready { songs, .. }) => songs.to_vec(),
        _ => panic!("the album's songs"),
    };
    assert!(urls.iter().all(|u| u.starts_with(&format!("http://127.0.0.1:{}/media/", pc.port)) && !u.contains("Desk")), "{urls:?}");
    assert_eq!(p.lib.track(&urls[1]).map(|t| t.title.as_str()), Some("Two"), "shown with their tags");

    // ---- played from their addresses, one after the other
    let play = wait_text(&ctx, &mut p, "Play");
    click(&ctx, &mut p, play.center());
    let playing = |p: &Player| p.now.as_ref().filter(|n| n.active).map(|n| n.path.clone());
    run_until(&ctx, &mut p, "the first song", |p| playing(p).as_deref() == Some(urls[0].as_str()));
    assert!(p.engine.last_error.is_empty(), "{}", p.engine.last_error);
    run_until(&ctx, &mut p, "the second song", |p| playing(p).as_deref() == Some(urls[1].as_str()));
    let texts = settle(&ctx, &mut p);
    assert!(texts.iter().any(|(t, r)| t == "Two" && r.top() < 80.0), "the playback bar shows the song's title");
    // never this library's: no like, no history, not the song to come back to
    p.toggle_like(&urls[1]);
    assert!(p.state.liked.is_empty());
    assert!(!upnp::is_network_path(&p.state.last_path), "{}", p.state.last_path);
    run_until(&ctx, &mut p, "the album to end", |p| !p.is_playing());
    p.flush_listening();
    assert!(p.recently_played().is_empty(), "no plays in this library's history");
    p.save_state();
    assert_eq!(playerstate::load(None).network_places, [location.clone()], "the address is kept");

    // ---- sharing this library: on, named, said in Settings → Network, off again
    let my_ssdp = free_udp_port();
    p.net.config = Some(Config { name: String::new(), port: 0, ssdp_port: my_ssdp, announce: false, udn: netshare::udn_for("this-mac"), covers: Some(tmp.join("my-covers")) });
    p.scanner.cfg.share_name = "Studio Mac".into();
    p.scanner.cfg.share_library = true;
    run_until(&ctx, &mut p, "sharing to start", |p| p.net.server.is_some());
    let port = p.net.server.as_ref().unwrap().port;
    let dev = upnp::describe(&format!("http://127.0.0.1:{port}/description.xml")).unwrap();
    assert_eq!(dev.name, "Studio Mac");
    let shared = upnp::browse(&dev.control, "all").unwrap();
    assert_eq!(shared.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(), ["My Own"], "only this library's songs");
    p.settings_group = realhires::settings::GROUPS.iter().position(|g| *g == "Network").unwrap();
    p.go(Page::Settings);
    let texts = settle(&ctx, &mut p);
    for t in ["Share my library on the local network", "Name other devices show", "Your library is shared on the network as “Studio Mac”."] {
        assert!(has(&texts, t), "{t:?} in Settings → Network");
    }
    p.scanner.cfg.share_library = false;
    run_until(&ctx, &mut p, "sharing to stop", |p| p.net.server.is_none());
    let t0 = Instant::now();
    while upnp::describe(&format!("http://127.0.0.1:{port}/description.xml")).is_ok() {
        assert!(t0.elapsed() < Duration::from_secs(10), "the server stopped");
        std::thread::sleep(Duration::from_millis(50));
    }
    drop(pc);
    let _ = std::fs::remove_dir_all(&tmp);
}
