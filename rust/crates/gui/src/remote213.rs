//! 2.13 (issue #13 item 10, third batch) in the egui player (the tests; Rust app only),
//! headlessly in a 1024 x 768 window like the CI runners' screens.  Everything runs on
//! 127.0.0.1.
//!
//! * Controlled: with Let paired computers control this player on, the player runs the
//!   remote's server; Settings → Network shows a pairing code (Pair a Computer…), another
//!   computer (the test, with the core's client) pairs with it, and its commands play an
//!   album found by a search, pause, go on, go back, seek, set the volume and change Up Next;
//!   what the player plays is answered with codes, never paths.  Remove in Settings → Network
//!   ends the pairing, and turning the setting off stops the server.
//! * Controlling: the Network page lists a player to control (a core `remote::Server`, its
//!   `Hub` standing for the other computer), its page refuses a wrong code and pairs with the
//!   right one, then shows what it plays and sends Pause, Next, a song of Up Next, Remove and
//!   an album found by a search; a pairing removed there asks to pair again.

use egui::{pos2, vec2, Event, Pos2, Rect};
use realhires::musiclib::Track;
use realhires::remote::{self, Command as Cmd, Hub, Song, Status};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, netshare, playerstate};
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

/// Frames until a text starting with `text` is drawn on the page (below the playback bar,
/// right of the sidebar); where it is.
fn wait_text(ctx: &egui::Context, p: &mut Player, text: &str) -> Rect {
    let t0 = Instant::now();
    loop {
        let texts = run(ctx, p, vec![]);
        if let Some((_, r)) = texts.iter().rev().find(|(t, r)| t.starts_with(text) && r.top() > 70.0 && r.bottom() < H && r.left() > 240.0) {
            return *r;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "{text:?} never shown: {:?}", texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The page's text exactly `text` in the row of `row` (the same height), right of it.
fn beside(texts: &[(String, Rect)], row: Rect, text: &str) -> Rect {
    texts
        .iter()
        .filter(|(t, r)| t == text && (r.center().y - row.center().y).abs() < 10.0 && r.left() > row.left())
        .map(|(_, r)| *r)
        .min_by(|a, b| a.left().total_cmp(&b.left()))
        .unwrap_or_else(|| panic!("{text:?} beside {row:?}"))
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(5.0, H - 5.0))]);
}

fn song(dir: &std::path::Path, n: usize, title: &str, seconds: f64) -> Track {
    let path = realhires::paths::abspath(&dir.join(format!("0{n} {title}.flac")).to_string_lossy());
    let src = format!("sine=frequency={}:sample_rate=8000:duration={seconds}", 300 + 60 * n);
    let meta = [format!("title={title}"), "artist=Desk Band".into(), "album=Desk Album".into(), format!("track={n}")];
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
        album: "Desk Album".into(),
        track: n as i64,
        duration: seconds,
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

fn playing(p: &Player) -> Option<String> {
    p.now.as_ref().filter(|n| n.active).map(|n| std::path::Path::new(&n.path).file_name().unwrap().to_string_lossy().into_owned())
}

#[test]
fn this_player_is_paired_and_controlled_from_another_computer_213() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-remote213a-{}", std::process::id()));
    isolate(&tmp);
    let album = tmp.join("Music").join("Desk Album");
    std::fs::create_dir_all(&album).unwrap();
    for (i, t) in ["One", "Two", "Three"].iter().enumerate() {
        song(&album, i + 1, t, 8.0);
    }
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    cfg.share_name = "Office PC".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());

    // ---- turned on: the server runs and knows the library
    p.remote.config = Some(remote::Config { port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-remote"), covers: Some(tmp.join("rc")) });
    p.scanner.cfg.remote_control = true;
    run_until(&ctx, &mut p, "the server", |p| p.remote.server.is_some() && p.remote.hub.as_ref().is_some_and(|h| h.songs().len() == 3));
    let base = format!("http://127.0.0.1:{}", p.remote.server.as_ref().unwrap().port);
    let player = remote::describe(&format!("{base}/description.xml")).unwrap();
    assert_eq!(player.name, "Office PC", "named as the library is shared");

    // ---- Settings → Network: the pairing code
    p.settings_group = crate::pages::settings_tab_of("Network");
    p.go(Page::Settings);
    let has = |texts: &[(String, Rect)], t: &str| texts.iter().any(|(s, _)| s.starts_with(t));
    let texts = settle(&ctx, &mut p);
    for t in ["Let paired computers control this player", "Control from another computer", "Paired computers can control this player."] {
        assert!(has(&texts, t), "{t:?} in Settings → Network");
    }
    // ---- 2.29 (item 26): a phone's browser is a remote too: its address, and the page in the
    // app's language (`phone229.rs` in the core tests the page itself)
    let address = p.remote.phone_address.clone().expect("the phone's address");
    assert!(address.starts_with("http://") && address.ends_with('/'), "{address}");
    assert!(has(&texts, "From a phone on the same network") && has(&texts, &address), "{address}");
    let page = |p: &Player| p.remote.hub.as_ref().unwrap().page();
    assert!(page(&p).contains("<html lang=\"en\">"));
    i18n::set_thread_language("日本語");
    settle(&ctx, &mut p);
    assert!(page(&p).contains("<html lang=\"ja\">"), "in Japanese once the app is");
    i18n::set_thread_language("English");
    settle(&ctx, &mut p);
    assert!(page(&p).contains("<html lang=\"en\">"));
    let pair = wait_text(&ctx, &mut p, "Pair a Computer…");
    click(&ctx, &mut p, pair.center());
    let code = p.remote.hub.as_ref().unwrap().code().expect("a code is shown").0;
    let shown = format!("{} {}", &code[..3], &code[3..]);
    wait_text(&ctx, &mut p, &shown);
    assert!(has(&settle(&ctx, &mut p), "On the other computer or phone, open Network, choose “Office PC” and type this code"));
    // ---- the other computer pairs with it
    assert_eq!(remote::status(&base, &"0".repeat(64)).unwrap_err(), remote::NOT_PAIRED, "nothing without pairing");
    let (token, name, _) = remote::pair(&base, &code, "Studio Mac", "uuid:studio-mac").unwrap();
    assert_eq!(name, "Office PC");
    wait_text(&ctx, &mut p, "Studio Mac is paired and can control this player now.");
    wait_text(&ctx, &mut p, "Studio Mac · paired on ");
    assert_eq!(p.state.remote_paired.len(), 1);
    assert_eq!(playerstate::load(None).remote_paired, p.state.remote_paired, "kept in player.json");
    assert!(!std::fs::read_to_string(tmp.join("player.json")).unwrap().contains(&token), "only the token's hash is kept");

    // ---- an album found by a search, played from the other computer
    let found = remote::search(&base, &token, "desk album").unwrap();
    assert_eq!(found.albums.len(), 1);
    let codes = found.albums[0].codes.clone();
    remote::command(&base, &token, &Cmd::Play { codes: codes.clone(), start: 0, name: "Desk Album".into() }).unwrap();
    run_until(&ctx, &mut p, "the album to play", |p| playing(p).as_deref() == Some("01 One.flac"));
    let t0 = Instant::now();
    let status = loop {
        run(&ctx, &mut p, vec![]);
        let s = remote::status(&base, &token).unwrap();
        if s.playing && s.song.as_ref().is_some_and(|x| x.title == "One") {
            break s;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "{s:?}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.up_next.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Two", "Three"]);
    assert_eq!(status.song.as_ref().unwrap().code, codes[0]);
    assert!(status.up_next.iter().all(|s| !s.code.contains('/') && !s.code.contains('\\') && !s.code.contains("Desk")), "codes, never paths");
    assert_eq!(p.queue_name, "Desk Album");

    // ---- pause and play, next and back, seek, volume
    let send = |c: Cmd| remote::command(&base, &token, &c).unwrap();
    send(Cmd::PlayPause);
    run_until(&ctx, &mut p, "the pause", |p| !p.is_playing());
    send(Cmd::PlayPause);
    run_until(&ctx, &mut p, "playing again", |p| p.is_playing());
    send(Cmd::Next);
    run_until(&ctx, &mut p, "the next song", |p| playing(p).as_deref() == Some("02 Two.flac"));
    send(Cmd::Previous);
    run_until(&ctx, &mut p, "the song before", |p| playing(p).as_deref() == Some("01 One.flac"));
    send(Cmd::Seek(5.0));
    run_until(&ctx, &mut p, "the seek", |p| p.engine.position().is_some_and(|x| x >= 4.9));
    send(Cmd::Volume(0.25));
    run_until(&ctx, &mut p, "the volume", |p| (p.state.volume - 0.25).abs() < 1e-9);

    // ---- Up Next: Play Next, Remove, play one of it now
    send(Cmd::PlayNext(vec![codes[2].clone()]));
    run_until(&ctx, &mut p, "Play Next", |p| p.queue.as_ref().is_some_and(|q| q.up_next(5).first().is_some_and(|x| x.ends_with("03 Three.flac"))));
    let up_next = |p: &Player| p.queue.as_ref().map(|q| q.up_next(10)).unwrap_or_default();
    let before = up_next(&p);
    send(Cmd::Remove(0));
    run_until(&ctx, &mut p, "the removal", |p| up_next(p) == before[1..]);
    let list = up_next(&p);
    assert!(!list.is_empty());
    send(Cmd::Jump(list.len() - 1));
    let name = std::path::Path::new(list.last().unwrap()).file_name().unwrap().to_string_lossy().into_owned();
    run_until(&ctx, &mut p, "a song of Up Next", |p| playing(p).as_deref() == Some(name.as_str()));
    assert_eq!(remote::command(&base, &token, &Cmd::AddToQueue(vec!["abcdef".into()])).unwrap_err(), remote::NO_SUCH_SONG);

    // ---- Remove: the pairing ends
    p.go(Page::Settings);
    let row = wait_text(&ctx, &mut p, "Studio Mac · paired on ");
    let texts = settle(&ctx, &mut p);
    let remove = beside(&texts, row, "Remove");
    click(&ctx, &mut p, remove.center());
    assert!(p.state.remote_paired.is_empty());
    assert_eq!(remote::status(&base, &token).unwrap_err(), remote::NOT_PAIRED);
    assert!(playerstate::load(None).remote_paired.is_empty());

    // ---- turned off: the server stops
    p.scanner.cfg.remote_control = false;
    run_until(&ctx, &mut p, "the server to stop", |p| p.remote.server.is_none());
    let t0 = Instant::now();
    while remote::describe(&format!("{base}/description.xml")).is_ok() {
        assert!(t0.elapsed() < Duration::from_secs(10), "the server stopped");
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn another_computers_player_is_paired_and_controlled_213() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-remote213b-{}", std::process::id()));
    isolate(&tmp);
    // the other computer's player: three songs (only their tags are needed here)
    let tracks: Vec<Track> = ["One", "Two", "Three"]
        .iter()
        .enumerate()
        .map(|(i, t)| Track {
            path: format!("/pc/Desk Album/0{} {t}.flac", i + 1),
            title: t.to_string(),
            artist: "Desk Band".into(),
            album: "Desk Album".into(),
            track: i as i64 + 1,
            duration: 200.0,
            ..Default::default()
        })
        .collect();
    let hub = Hub::new("Office PC", vec![]);
    hub.set_songs(remote::Songs::new(&tracks));
    hub.set_status(Status {
        song: Some(Song::of(&tracks[0])),
        playing: true,
        position: 12.0,
        volume: 0.5,
        up_next: vec![Song::of(&tracks[1]), Song::of(&tracks[2])],
        up_next_count: 2,
        ..Default::default()
    });
    let ssdp = free_udp_port();
    let pc = remote::Server::start(remote::Config { port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("pc-remote"), covers: Some(tmp.join("pc")) }, hub.clone()).unwrap();
    let location = format!("http://127.0.0.1:{}/description.xml", pc.port);
    // this computer: one song of its own
    let mine = tmp.join("Music").join("Mine");
    std::fs::create_dir_all(&mine).unwrap();
    song(&mine, 1, "My Own", 1.5);
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    cfg.share_name = "Studio Mac".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.library_updating());

    // ---- the Network page finds it
    p.net.search_target = Some(std::net::SocketAddr::from(([127, 0, 0, 1], ssdp)));
    p.go(Page::Network(String::new()));
    run_until(&ctx, &mut p, "the search", |p| p.net.searched && !p.net.searching);
    assert_eq!(p.remote.players.len(), 1, "{:?}", p.remote.players);
    wait_text(&ctx, &mut p, "Players to control");
    let row = wait_text(&ctx, &mut p, "Office PC");
    let has = |texts: &[(String, Rect)], t: &str| texts.iter().any(|(s, _)| s.starts_with(t));
    assert!(has(&settle(&ctx, &mut p), "Not paired yet · 127.0.0.1"));
    click(&ctx, &mut p, row.center());
    assert_eq!(p.page, Page::Network(crate::remotectl::remote_key(&location)));

    // ---- pairing: a wrong code, then the code it shows
    wait_text(&ctx, &mut p, "To control Office PC or use its library from here, pair this computer with it once");
    let code = hub.new_code();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    p.remote.views.get_mut(&location).unwrap().code = wrong.into();
    let pair = wait_text(&ctx, &mut p, "Pair");
    click(&ctx, &mut p, pair.center());
    wait_text(&ctx, &mut p, "The code is not right.");
    assert!(p.state.remote_links.is_empty());
    p.remote.views.get_mut(&location).unwrap().code = code.clone();
    click(&ctx, &mut p, pair.center());
    run_until(&ctx, &mut p, "the pairing", |p| p.state.remote_links.len() == 1);
    assert!(matches!(hub.take_events().as_slice(), [remote::Event::Paired(x)] if x.name == "Studio Mac"));
    assert_eq!(playerstate::load(None).remote_links.len(), 1, "kept in player.json");
    assert_eq!(p.state.remote_links[0].name, "Office PC");

    // ---- what it plays, and its controls
    wait_text(&ctx, &mut p, "Desk Band — Desk Album");
    wait_text(&ctx, &mut p, "One");
    let pause = wait_text(&ctx, &mut p, "Pause");
    click(&ctx, &mut p, pause.center());
    let next = wait_text(&ctx, &mut p, "Next");
    click(&ctx, &mut p, next.center());
    let t0 = Instant::now();
    let mut got = vec![];
    while got.len() < 2 {
        run(&ctx, &mut p, vec![]);
        got.extend(hub.take_commands());
        assert!(t0.elapsed() < Duration::from_secs(20), "{got:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(got, [Cmd::PlayPause, Cmd::Next]);
    // Up Next: a song now, and a removal
    let three = wait_text(&ctx, &mut p, "Three — Desk Band");
    click(&ctx, &mut p, three.center());
    let texts = settle(&ctx, &mut p);
    let remove = beside(&texts, three, "Remove");
    click(&ctx, &mut p, remove.center());
    let t0 = Instant::now();
    let mut got = vec![];
    while got.len() < 2 {
        run(&ctx, &mut p, vec![]);
        got.extend(hub.take_commands());
        assert!(t0.elapsed() < Duration::from_secs(20), "{got:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(got, [Cmd::Jump(1), Cmd::Remove(1)]);

    // ---- its library: an album found and played there
    p.remote.views.get_mut(&location).unwrap().query = "desk".into();
    let search = wait_text(&ctx, &mut p, "Search");
    click(&ctx, &mut p, search.center());
    let album = wait_text(&ctx, &mut p, "Desk Album — Desk Band (3 songs)");
    let texts = settle(&ctx, &mut p);
    let play = beside(&texts, album, "Play");
    click(&ctx, &mut p, play.center());
    let t0 = Instant::now();
    let got = loop {
        run(&ctx, &mut p, vec![]);
        let got = hub.take_commands();
        if !got.is_empty() {
            break got;
        }
        assert!(t0.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    };
    let codes: Vec<String> = tracks.iter().map(|t| netshare::song_hash(&t.path)).collect();
    assert_eq!(got, [Cmd::Play { codes, start: 0, name: "Desk Album".into() }]);

    // ---- the pairing removed there: pair again
    hub.forget(&hub.paired()[0].id.clone());
    wait_text(&ctx, &mut p, "Office PC no longer accepts this computer. Pair them again.");
    assert!(p.state.remote_links.is_empty());
    drop(pc);
    let _ = std::fs::remove_dir_all(&tmp);
}
