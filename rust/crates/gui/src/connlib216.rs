//! 2.16: another computer's library used as this computer's own (`connlib.rs`; the tests,
//! Rust app only), headlessly in a 1024 x 768 window like the CI runners' screens.  Everything
//! runs on 127.0.0.1.
//!
//! * Using it (the Mac): a paired player's page on the Network page has Use This Library; the
//!   library of the other computer (a core `remote::Server` with its `Hub` and a `netshare`
//!   server for its songs, standing for the PC) then fills every page, with its likes,
//!   playlists and play history; a bar above the page names it and has Disconnect.  Likes,
//!   playlists and plays heard here are sent to it, its own changes arrive here, its songs'
//!   files are never changed from here, player.json keeps this computer's own data, the
//!   choice is made again at the next start, and Disconnect brings this computer's library
//!   back.
//! * Offering it (the PC): with Share my library on, the player's paired server runs even
//!   while it is not controlled, pairs a computer, offers it the library (codes, never paths),
//!   and saves its changes as its own: likes, playlists and plays.

use egui::{pos2, vec2, Event, Pos2, Rect};
use realhires::connlib::{self, Change, Data};
use realhires::musiclib::Track;
use realhires::netshare::{self, Library, Titles};
use realhires::playerstate::PlayerState;
use realhires::remote::{self, Hub, Link, Offer};
use realhires::settings::Settings;
use realhires::stats::Play;
use realhires::{i18n, musiclib, playerstate};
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

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&mut Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Frames until a text starting with `text` is drawn right of the sidebar and below the
/// playback bar; where it is.
fn wait_text(ctx: &egui::Context, p: &mut Player, text: &str) -> Rect {
    let t0 = Instant::now();
    loop {
        let texts = run(ctx, p, vec![]);
        if let Some((_, r)) = texts.iter().rev().find(|(t, r)| t.starts_with(text) && r.top() > 70.0 && r.bottom() < H && r.left() > 200.0) {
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
    let src = format!("sine=frequency={}:sample_rate=8000:duration=3", 300 + 60 * n);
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
        duration: 3.0,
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

fn has(texts: &[(String, Rect)], t: &str) -> bool {
    texts.iter().any(|(s, _)| s.starts_with(t))
}

/// The changes the other computer received until `done` holds.
fn changes_until(ctx: &egui::Context, p: &mut Player, hub: &Hub, what: &str, done: impl Fn(&[Change]) -> bool) -> Vec<Change> {
    let t0 = Instant::now();
    let mut got = vec![];
    loop {
        got.extend(hub.take_changes().into_iter().flat_map(|(_, c)| c));
        if done(&got) {
            return got;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}: {got:?}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn another_computers_library_is_used_here_and_changed_there_216() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connlib216a-{}", std::process::id()));
    isolate(&tmp);

    // ---- the other computer: three songs, one liked, a playlist, a play; its songs streamed
    let pc_dir = tmp.join("PC").join("Desk Album");
    std::fs::create_dir_all(&pc_dir).unwrap();
    let pc_songs: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&pc_dir, i + 1, t, "Desk Album")).collect();
    let media = netshare::Server::start(
        netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-media"), covers: Some(tmp.join("pc-covers")) },
        Library::new(&pc_songs, &[], &Titles::default()),
    )
    .unwrap();
    let mut pc = PlayerState::default();
    pc.set_liked(&pc_songs[0].path, true);
    let morning = pc.create_playlist("Morning", &[pc_songs[1].path.clone(), pc_songs[0].path.clone()], 1000.0);
    let pc_history = tmp.join("pc-history.sqlite");
    musiclib::Library::open(Some(&pc_history)).unwrap().add_plays(&[Play {
        path: pc_songs[0].path.clone(),
        started: 1_700_000_000.0,
        seconds: 3.0,
        duration: 3.0,
        title: "One".into(),
        artist: "Desk Band".into(),
        album: "Desk Album".into(),
        ..Default::default()
    }]);
    let hub = Hub::new("Office PC", vec![]);
    hub.set_songs(remote::Songs::new(&pc_songs));
    hub.set_control(false);
    let offer = |generation: u64, pc: &PlayerState| Offer { generation, media_port: media.port, data: Data::of(pc), history: Some(pc_history.clone()), ..Default::default() };
    hub.set_offer(Some(offer(1, &pc)));
    let server = remote::Server::start(
        remote::Config { port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-remote"), covers: Some(tmp.join("pc-rc")) },
        hub.clone(),
    )
    .unwrap();
    let base = format!("http://127.0.0.1:{}", server.port);
    let location = format!("{base}/description.xml");
    let url = |t: &Track| connlib::media_url("127.0.0.1", media.port, &netshare::song_hash(&t.path), "flac");
    let urls: Vec<String> = pc_songs.iter().map(url).collect();

    // ---- this computer: a song of its own, liked, in a playlist of its own
    let mine = tmp.join("Music").join("Mine");
    std::fs::create_dir_all(&mine).unwrap();
    let my_song = song(&mine, 1, "My Own", "Mine");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg.clone(), vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.library_updating());
    p.state.set_liked(&my_song.path, true);
    let my_list = p.state.create_playlist("Mine", &[my_song.path.clone()], 1.0);
    p.save_state();

    // ---- not paired: nothing to use
    p.connect_library(&location);
    assert_eq!(p.connlib.error, "Pair this computer with it first.");
    assert!(p.connlib.connected.is_none() && p.connlib.connecting().is_none());
    p.disconnect_library();
    assert!(p.connlib.error.is_empty());

    // ---- paired (as the Network page pairs): its page has Use This Library
    let code = hub.new_code();
    let (token, name, udn) = remote::pair(&base, &code, "Studio Mac", "uuid:studio-mac").unwrap();
    p.state.remote_links.push(Link { name, location: location.clone(), udn, token, phone: false, key: String::new(), ..Default::default() });
    p.go(Page::Network(crate::remotectl::remote_key(&location)));
    wait_text(&ctx, &mut p, "Its library");
    wait_text(&ctx, &mut p, "Shows its songs, playlists and likes on every page here");
    // it shares its library but is not controlled: said so, without "does not answer"
    wait_text(&ctx, &mut p, "Office PC does not let paired computers control what it plays.");
    assert!(!has(&settle(&ctx, &mut p), "Office PC does not answer."));
    let use_it = wait_text(&ctx, &mut p, "Use This Library");
    click(&ctx, &mut p, use_it.center());
    run_until(&ctx, &mut p, "the connection", |p| p.connlib.connected.is_some());

    // ---- its library on every page, with its likes, playlists and history
    assert_eq!(p.page, Page::Library);
    let mut paths: Vec<String> = p.lib.tracks.iter().map(|t| t.path.clone()).collect();
    paths.sort();
    let mut want = urls.clone();
    want.sort();
    assert_eq!(paths, want, "the other computer's songs, by their addresses");
    assert!(p.lib.track(&urls[1]).is_some_and(|t| t.title == "Two" && t.album == "Desk Album"), "with their tags");
    assert_eq!(p.lib.albums.len(), 1);
    assert_eq!(p.state.liked, [urls[0].clone()]);
    assert_eq!(p.state.playlists.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Morning"]);
    assert_eq!(p.state.playlist(&morning).unwrap().songs, [urls[1].clone(), urls[0].clone()]);
    assert_eq!(p.recently_played().iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), [urls[0].clone()], "its history");
    wait_text(&ctx, &mut p, "Using the library of Office PC.");
    let disconnect = wait_text(&ctx, &mut p, "Disconnect");
    // the bar is there in every layout
    for style in ["mainstream", "ethical", "skinhead", "standard"] {
        p.change_layout("style", realhires::json::Value::Str(style.into()));
        wait_text(&ctx, &mut p, "Using the library of Office PC.");
    }
    // player.json keeps this computer's own data, and which library is in use
    let saved = playerstate::load(None);
    assert_eq!(saved.liked, [my_song.path.clone()]);
    assert_eq!(saved.playlists.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), [my_list.as_str()]);
    assert_eq!(saved.connected_library, location);
    assert!(!std::fs::read_to_string(tmp.join("player.json")).unwrap().contains("/media/"), "none of its addresses");

    // ---- a like and a playlist made here are sent to it, by code
    p.toggle_like(&urls[1]);
    let code2 = netshare::song_hash(&pc_songs[1].path);
    changes_until(&ctx, &mut p, &hub, "the like", |c| c.contains(&Change::Like { code: code2.clone(), on: true }));
    let new_list = p.state.create_playlist("From the Mac", &[urls[2].clone()], 2000.0);
    p.save_state();
    let got = changes_until(&ctx, &mut p, &hub, "the playlist", |c| c.iter().any(|c| matches!(c, Change::Playlist { id, .. } if *id == new_list)));
    assert!(
        got.contains(&Change::Playlist { id: new_list.clone(), name: "From the Mac".into(), created: 2000.0, songs: vec![netshare::song_hash(&pc_songs[2].path)], before: None }),
        "{got:?}"
    );
    assert_eq!(playerstate::load(None).liked, [my_song.path.clone()], "still this computer's own in player.json");
    // its songs' files are changed only there
    p.ask_delete(&[urls[0].clone()], None);
    assert!(p.confirm.is_none(), "no Delete Song question");
    assert!(p.lcd_note.as_ref().is_some_and(|n| n.0.starts_with("The songs' tags, lyrics, covers and files are changed on Office PC itself.")), "{:?}", p.lcd_note);
    assert!(p.message.is_none(), "2.38.1: a message with a time moves playback on to the next song");
    p.lcd_note = None;

    // ---- a song heard here goes into its history
    p.play_list(urls.clone(), Some(&urls[2]), "Desk Album");
    run_until(&ctx, &mut p, "the song to play", |p| p.now.as_ref().is_some_and(|n| n.active && n.path == urls[2]) && p.engine.position().is_some_and(|x| x >= 1.3));
    assert!(p.engine.last_error.is_empty(), "{}", p.engine.last_error);
    p.play_list(urls.clone(), Some(&urls[0]), "Desk Album");
    let code3 = netshare::song_hash(&pc_songs[2].path);
    let got = changes_until(&ctx, &mut p, &hub, "the play", |c| c.iter().any(|c| matches!(c, Change::Plays(v) if v.iter().any(|x| x.path == code3))));
    let heard = got.iter().find_map(|c| match c {
        Change::Plays(v) => v.iter().find(|x| x.path == code3).cloned(),
        _ => None,
    });
    assert!(heard.is_some_and(|x| x.seconds >= 1.0 && x.title == "Three"), "{got:?}");
    assert!(p.recently_played().iter().any(|(x, _)| *x == urls[2]), "shown in its history here too");

    // ---- a change made there arrives here
    pc.set_disliked(&pc_songs[2].path, true);
    hub.set_offer(Some(offer(2, &pc)));
    run_until(&ctx, &mut p, "its change", |p| p.state.disliked == [urls[2].clone()]);

    // ---- the next start uses it again
    p.save_state();
    drop(p);
    let mut p = Player::new(&ctx, cfg.clone(), vec![]);
    run_until(&ctx, &mut p, "the connection at the start", |p| p.connlib.connected.is_some() && p.lib.tracks.len() == 3);
    assert_eq!(p.state.disliked, [urls[2].clone()]);

    // ---- Disconnect: this computer's own library is back
    p.go(Page::Albums);
    let disconnect_now = wait_text(&ctx, &mut p, "Disconnect");
    assert!((disconnect_now.top() - disconnect.top()).abs() < 200.0);
    click(&ctx, &mut p, disconnect_now.center());
    assert!(p.connlib.connected.is_none());
    run_until(&ctx, &mut p, "this computer's library", |p| p.lib.tracks.len() == 1 && !p.library_updating());
    assert_eq!(p.lib.tracks[0].path, my_song.path);
    assert_eq!(p.state.liked, [my_song.path.clone()]);
    assert_eq!(p.state.playlists.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Mine"]);
    assert!(p.recently_played().is_empty(), "this computer's own history");
    assert!(p.state.connected_library.is_empty());
    assert!(playerstate::load(None).connected_library.is_empty());
    assert!(!has(&settle(&ctx, &mut p), "Using the library of"));
    drop(p);
    server.stop();
    media.stop();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn this_library_is_used_by_a_paired_computer_216() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connlib216b-{}", std::process::id()));
    isolate(&tmp);
    let album = tmp.join("Music").join("Desk Album");
    std::fs::create_dir_all(&album).unwrap();
    let songs: Vec<Track> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&album, i + 1, t, "Desk Album")).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    cfg.share_name = "Office PC".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 2 && !p.library_updating());

    // ---- shared, not controlled: the paired server runs and offers the library
    p.net.config = Some(netshare::Config { name: String::new(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-pc"), covers: Some(tmp.join("pc-covers")) });
    p.remote.config = Some(remote::Config { port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-remote"), covers: Some(tmp.join("rc")) });
    p.scanner.cfg.share_library = true;
    run_until(&ctx, &mut p, "the servers", |p| {
        p.net.server.is_some() && p.remote.server.is_some() && p.remote.hub.as_ref().is_some_and(|h| h.songs().len() == 2 && h.offer().is_some())
    });
    assert!(!p.scanner.cfg.remote_control);
    assert!(p.remote_state_text().contains("Computers paired here can use this library as their own"), "{}", p.remote_state_text());
    let base = format!("http://127.0.0.1:{}", p.remote.server.as_ref().unwrap().port);
    let hub = p.remote.hub.clone().unwrap();
    let code = hub.new_code();
    let (token, _, _) = remote::pair(&base, &code, "Studio Mac", "uuid:studio-mac").unwrap();
    run_until(&ctx, &mut p, "the pairing", |p| p.remote.notice == "Studio Mac is paired and can use this library now.");
    assert_eq!(remote::status(&base, &token).unwrap_err(), remote::NOT_CONTROLLED, "not controlled");

    // ---- its library, by code
    let snap = remote::library(&base, &token, None, "").unwrap().expect("the library");
    assert_eq!(snap.name, "Office PC");
    assert_eq!(snap.media_port, p.net.server.as_ref().unwrap().port);
    assert_eq!(snap.songs.len(), 2);
    assert!(snap.liked.is_empty());
    let text = snap.to_json();
    assert!(!text.contains("Desk Album/0") && !text.contains("Desk Album\\\\0"), "never a path: {text}");
    assert_eq!(remote::library(&base, &token, Some(snap.generation), "").unwrap(), None, "unchanged");

    // ---- its changes, saved here as this library's own
    let code1 = netshare::song_hash(&songs[0].path);
    let code2 = netshare::song_hash(&songs[1].path);
    let changes = vec![
        Change::Like { code: code2.clone(), on: true },
        Change::Playlist { id: "mac-list".into(), name: "From the Mac".into(), created: 5.0, songs: vec![code2.clone(), code1.clone()], before: None },
        Change::Plays(vec![Play { path: code1.clone(), started: 1_700_000_100.0, seconds: 2.5, duration: 3.0, title: "One".into(), ..Default::default() }]),
    ];
    remote::send_changes(&base, &token, &changes, "").unwrap();
    run_until(&ctx, &mut p, "the changes", |p| p.state.is_liked(&songs[1].path) && p.state.playlist("mac-list").is_some());
    assert_eq!(p.state.playlist("mac-list").unwrap().songs, [songs[1].path.clone(), songs[0].path.clone()]);
    assert!(p.recently_played().iter().any(|(x, _)| *x == songs[0].path), "the play is in this library's history");
    let saved = playerstate::load(None);
    assert!(saved.is_liked(&songs[1].path), "saved in player.json");
    // offered again with them
    let t0 = Instant::now();
    let again = loop {
        if let Some(s) = remote::library(&base, &token, Some(snap.generation), "").unwrap() {
            break s;
        }
        assert!(t0.elapsed() < Duration::from_secs(20), "the library changed");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(again.liked, [code2.clone()]);
    assert!(again.playlists.iter().any(|l| l.id == "mac-list"));
    assert_eq!(again.plays.len(), 1);

    // ---- no longer shared: the server stops (it is not controlled either)
    p.scanner.cfg.share_library = false;
    run_until(&ctx, &mut p, "the server to stop", |p| p.remote.server.is_none());
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
