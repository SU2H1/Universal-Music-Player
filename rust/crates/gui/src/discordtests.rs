//! The song playing now on Discord (`discordstatus.rs`; the test), headlessly in a 1024 x 768
//! window like the CI runners' screens, against a Discord, a MusicBrainz and a Cover Art
//! Archive of the test's own on this computer: nothing is told while the setting is off (as it
//! is at first); ticked in Settings → Scrobbling, the profile shows the song with its cover,
//! follows Next and a seek, shows nothing while paused, and is cleared when the setting is
//! turned off.  (A Unix socket stands in for Discord, so this runs on macOS and Linux; the
//! core's `tests/discord.rs` also uses Windows' named pipe.)

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, PointerButton, Rect};
use realhires::discord::{self, State, Timing};
use realhires::json::{self, Value};
use realhires::settings::Settings;
use realhires::{coverart, i18n, musiclib, playerstate, webinfo};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;
const SETTING: &str = "Show what I'm playing on Discord";

/// What Discord was told: every activity, and whether the program is still there.
#[derive(Default)]
struct Told {
    greeted: usize,
    here: bool,
    activities: Vec<Value>,
}

fn talk(mut s: UnixStream, told: &Mutex<Told>) -> Option<()> {
    loop {
        let mut head = [0u8; 8];
        s.read_exact(&mut head).ok()?;
        let mut body = vec![0u8; u32::from_le_bytes(head[4..].try_into().unwrap()) as usize];
        s.read_exact(&mut body).ok()?;
        let v = json::parse(std::str::from_utf8(&body).unwrap()).unwrap();
        let reply = if head[0] == 0 {
            assert_eq!(v.get("client_id").and_then(Value::as_str), Some(discord::APP_ID));
            told.lock().unwrap().greeted += 1;
            r#"{"cmd":"DISPATCH","evt":"READY","data":{"user":{"username":"desk"}}}"#.to_string()
        } else {
            told.lock().unwrap().activities.push(v.get("args").unwrap().get("activity").unwrap().clone());
            format!(r#"{{"cmd":"SET_ACTIVITY","evt":null,"nonce":"{}"}}"#, v.get("nonce").and_then(Value::as_str).unwrap())
        };
        s.write_all(&1u32.to_le_bytes()).ok()?;
        s.write_all(&(reply.len() as u32).to_le_bytes()).ok()?;
        s.write_all(reply.as_bytes()).ok()?;
    }
}

/// MusicBrainz and the archive: the album, and a picture; every address asked.
fn web(asked: Arc<Mutex<Vec<String>>>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { continue };
            let mut head = vec![];
            let mut b = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && matches!(s.read(&mut b), Ok(1)) {
                head.push(b[0]);
            }
            let path = String::from_utf8_lossy(&head).split_whitespace().nth(1).unwrap_or("").to_string();
            let (status, kind, body): (_, _, &[u8]) = if path.starts_with("/release-group/") {
                (200, "image/png", b"\x89PNG\r\n\x1a\n and the picture")
            } else if path.contains("release-group") {
                (
                    200,
                    "application/json",
                    br#"{"release-groups":[{"id":"desk","title":"Desk Album","score":100,"artist-credit":[{"name":"Desk Band","artist":{"id":"a","name":"Desk Band"}}]}]}"#,
                )
            } else {
                (404, "application/json", b"{}")
            };
            asked.lock().unwrap().push(path);
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(body);
        }
    });
    base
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
    let mut texts = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
    out.drop_without_applying_deltas();
    texts
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn wait(ctx: &egui::Context, p: &mut Player, what: &str, told: &Mutex<Told>, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}: {:?}, {:?}", p.discord.state(), told.lock().unwrap().activities);
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn shows(ctx: &egui::Context, p: &mut Player, text: &str) -> bool {
    settle(ctx, p).iter().any(|(t, _)| t.contains(text))
}

/// Clicks the setting's tick box, which is on the row of its name.
fn tick(ctx: &egui::Context, p: &mut Player) {
    p.go(Page::Settings);
    p.settings_group = crate::pages::settings_tab_of("Scrobbling");
    let texts = settle(ctx, p);
    let name = texts.iter().find(|(t, _)| t == SETTING).unwrap_or_else(|| panic!("{SETTING:?} is not shown: {texts:?}")).1;
    let was = p.scanner.cfg.discord_status;
    // the control's column starts right of the widest name
    let names = texts.iter().filter(|(t, _)| t.contains("services") || t == SETTING).map(|(_, r)| r.right()).fold(name.right(), f32::max);
    for dx in [20.0, 24.0, 28.0, 32.0, 16.0] {
        let at = pos2(names + dx, name.center().y);
        run(ctx, p, vec![Event::PointerMoved(at)]);
        run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
        run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(1500) {
            if p.scanner.cfg.discord_status != was {
                return;
            }
            run(ctx, p, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    panic!("the tick box was not hit");
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").into()
}

fn picture(v: &Value) -> String {
    v.get("assets").map(|a| text(a, "large_image")).unwrap_or_default()
}

#[test]
fn discord_shows_what_plays_once_it_is_turned_on() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("umpdg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let album = tmp.join("Music").join("Desk Album");
    std::fs::create_dir_all(&album).unwrap();
    let asked: Arc<Mutex<Vec<String>>> = Default::default();
    let base = web(asked.clone());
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
    std::env::set_var(webinfo::SERVER_ENV, &base);
    std::env::set_var(coverart::SERVER_ENV, &base);
    let pipe = tmp.join("discord");
    std::env::set_var(discord::PIPE_ENV, &pipe);

    let told: Arc<Mutex<Told>> = Default::default();
    let listener = UnixListener::bind(&pipe).unwrap();
    let t = told.clone();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            t.lock().unwrap().here = true;
            talk(s, &t);
            t.lock().unwrap().here = false;
        }
    });

    for (n, title) in ["One", "Two"].iter().enumerate() {
        let out = album.join(format!("0{} file name.flac", n + 1));
        let src = format!("sine=frequency={}:sample_rate=8000:duration=60", 300 + 60 * n);
        let (title, track) = (format!("title={title}"), format!("track={}", n + 1));
        assert!(std::process::Command::new(realhires::probe::tool("ffmpeg"))
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", &src, "-metadata", &title, "-metadata", "artist=Desk Band", "-metadata", "album=Desk Album"])
            .args(["-metadata", &track, &out.to_string_lossy()])
            .status()
            .unwrap()
            .success());
    }
    let mut cfg = Settings::default();
    assert!(!cfg.discord_status, "off until the user turns it on");
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.online_info = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    p.discord.timing = Timing {
        settle: Duration::from_millis(50),
        gap: Duration::from_millis(100),
        retry: Duration::from_millis(100),
        again: Duration::from_secs(60),
        ..Default::default()
    };
    wait(&ctx, &mut p, "the library", &told, |p| p.lib.tracks.len() == 2 && !p.library_updating());

    // ---- off: Discord is not even asked for, and nothing is looked up
    p.go(Page::AllSongs);
    run(&ctx, &mut p, vec![]);
    p.toggle_play();
    wait(&ctx, &mut p, "the song", &told, |p| p.is_playing() && p.engine.position().is_some_and(|x| x > 0.3));
    assert_eq!((told.lock().unwrap().greeted, p.discord.state()), (0, None));
    assert!(asked.lock().unwrap().is_empty(), "{:?}", asked.lock().unwrap());

    // ---- turned on: the song, with its cover from the archive
    tick(&ctx, &mut p);
    assert!(p.scanner.cfg.discord_status);
    let cover = format!("{base}/release-group/desk/front-500");
    let last = |t: &Mutex<Told>| t.lock().unwrap().activities.last().cloned().unwrap_or(Value::Null);
    wait(&ctx, &mut p, "the cover", &told, |_| picture(&last(&told)) == cover);
    let v = last(&told);
    assert_eq!((v.get("type").and_then(Value::as_i64), text(&v, "state")), (Some(2), "Desk Band".into()));
    let first = text(&v, "details");
    assert!(first == "One" || first == "Two", "{first}");
    let time = |v: &Value, k: &str| v.get("timestamps").and_then(|t| t.get(k)).and_then(Value::as_i64).unwrap();
    assert!((time(&v, "end") - time(&v, "start") - 60_000).abs() < 500);
    assert_eq!(p.discord.state(), Some(State::Connected("desk".into())));
    assert!(shows(&ctx, &mut p, "Connected to Discord as desk."), "Settings says so");

    // ---- a seek and the next song; its cover is known already
    let looked_up = asked.lock().unwrap().len();
    p.seek(40.0);
    wait(&ctx, &mut p, "the seek", &told, |_| time(&last(&told), "start") < time(&v, "start") - 20_000);
    p.next();
    wait(&ctx, &mut p, "the next song", &told, |_| !["", first.as_str()].contains(&text(&last(&told), "details").as_str()));
    assert_eq!(picture(&last(&told)), cover);
    assert_eq!(asked.lock().unwrap().len(), looked_up, "one album is asked for once");

    // ---- paused: nothing; playing on: the song again
    p.toggle_play();
    wait(&ctx, &mut p, "the pause", &told, |_| last(&told).is_null());
    p.toggle_play();
    wait(&ctx, &mut p, "playing again", &told, |_| !last(&told).is_null());

    // ---- turned off: taken away, and Discord is left alone
    tick(&ctx, &mut p);
    wait(&ctx, &mut p, "Discord left alone", &told, |_| last(&told).is_null() && !told.lock().unwrap().here);
    assert_eq!(p.discord.state(), None);
    assert!(!shows(&ctx, &mut p, "Connected to Discord"));

    // ---- neither Discord nor the services saw a file's name or place
    let seen = format!("{:?} {:?}", told.lock().unwrap().activities, asked.lock().unwrap());
    assert!(!seen.contains("file name") && !seen.contains("file+name") && !seen.contains(".flac") && !seen.contains("Music\""), "{seen}");
    drop(p);
    for var in [webinfo::SERVER_ENV, coverart::SERVER_ENV, discord::PIPE_ENV] {
        std::env::remove_var(var);
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
