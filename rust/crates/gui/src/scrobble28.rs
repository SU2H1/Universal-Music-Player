//! 2.8 item 18 in the egui player (the test; Rust app only), headlessly in a 1024 x 768 window
//! like the CI runners' screens, against fake services on this computer (the tests never ask a
//! real one): Settings → Scrobbling signs in to a server like ListenBrainz (a wrong token is
//! refused), one like Last.fm (the browser page, asked again until the user allowed the app) and
//! Pleroma (the code from the server's page); a song that starts is "now playing" and counted
//! plays reach every service, without paths or file names; a busy service keeps its plays and
//! gets them later, one that refuses a play loses only that play, one that refuses the sign-in says so at the foot of the sidebar and gets
//! them after Sign In Again; Listening History shows the latest plays, top artists and top
//! songs, plays a song of the library and opens an artist; a service can be removed, the file
//! keeps everything, and with sending off nothing is queued.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::scrobble::{self as sc, Book, Period};
use realhires::settings::Settings;
use realhires::{musiclib, playerstate};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// The fake services: what ListenBrainz's submit answers, how often Last.fm's getSession was
/// asked, and every request (method, path and query, body, Authorization).
#[derive(Default)]
struct Fake {
    lb_status: u16,
    /// 2.38.2: a song whose plays the ListenBrainz-like server refuses, with all sent beside them
    lb_refuses: String,
    sessions: usize,
    asked: Vec<(String, String, String, String)>,
}

fn answer(f: &mut Fake, method: &str, path: &str, body: &str, auth: &str) -> (u16, Vec<(String, String)>, String) {
    let ok = |s: &str| (200, vec![], s.to_string());
    if let Some(rest) = path.strip_prefix("/lb") {
        return match (method, rest.split('?').next().unwrap_or("")) {
            ("GET", "/1/validate-token") if auth == "Token GOOD" => ok(r#"{"code": 200, "valid": true, "user_name": "lb user"}"#),
            ("GET", "/1/validate-token") => ok(r#"{"code": 200, "message": "Token invalid.", "valid": false}"#),
            ("POST", "/1/submit-listens") if !f.lb_refuses.is_empty() && body.contains(&f.lb_refuses) => {
                (400, vec![], r#"{"code": 400, "error": "track_name is not valid"}"#.into())
            }
            ("POST", "/1/submit-listens") => match f.lb_status {
                200 => ok(r#"{"status": "ok"}"#),
                503 => (503, vec![("Retry-After".into(), "1".into())], "{}".into()),
                s => (s, vec![], r#"{"code": 401, "error": "Invalid authorization token."}"#.into()),
            },
            ("GET", "/1/user/lb%20user/listen-count") => ok(r#"{"payload": {"count": 77}}"#),
            ("GET", "/1/user/lb%20user/listens") => ok(
                r#"{"payload": {"listens": [{"listened_at": 1765180800, "track_metadata": {"artist_name": "Lantern", "track_name": "Song 1", "release_name": "Harbour"}}, {"listened_at": 1765180000, "track_metadata": {"artist_name": "Nobody", "track_name": "Faraway"}}]}}"#,
            ),
            ("GET", "/1/stats/user/lb%20user/artists") => ok(r#"{"payload": {"artists": [{"artist_name": "Lantern", "listen_count": 12}, {"artist_name": "Nobody", "listen_count": 3}]}}"#),
            ("GET", "/1/stats/user/lb%20user/recordings") => ok(r#"{"payload": {"recordings": [{"track_name": "Song 2", "artist_name": "Lantern", "listen_count": 5}]}}"#),
            _ => (404, vec![], "{}".into()),
        };
    }
    if path.starts_with("/fm/2.0/") {
        let all = format!("{path} {body}");
        if all.contains("method=auth.getToken") {
            return ok(r#"{"token": "TOK"}"#);
        }
        if all.contains("method=auth.getSession") {
            f.sessions += 1;
            return if f.sessions < 3 { ok(r#"{"error": 14, "message": "Unauthorized Token - This token has not been authorized"}"#) } else { ok(r#"{"session": {"name": "fm user", "key": "SK"}}"#) };
        }
        if all.contains("method=track.updateNowPlaying") {
            return ok(r#"{"nowplaying": {}}"#);
        }
        if all.contains("method=track.scrobble") {
            let n = body.matches("timestamp%5B").count();
            return ok(&format!(r#"{{"scrobbles": {{"@attr": {{"accepted": {n}, "ignored": 0}}}}}}"#));
        }
        return ok(r#"{"error": 3, "message": "Invalid Method"}"#);
    }
    match (method, path) {
        ("POST", "/pl/api/v1/apps") => ok(r#"{"client_id": "CID", "client_secret": "CS"}"#),
        ("POST", "/pl/oauth/token") if body.contains("code=CODE") => ok(r#"{"access_token": "AT"}"#),
        ("GET", "/pl/api/v1/accounts/verify_credentials") if auth == "Bearer AT" => ok(r#"{"id": "7", "acct": "pl user"}"#),
        ("GET", p) if p.starts_with("/pl/api/v1/pleroma/accounts/7/scrobbles") => {
            ok(r#"[{"id": "1", "title": "Song 1", "artist": "Lantern", "album": "Harbour", "created_at": "2026-12-08T09:00:00.000Z"}]"#)
        }
        ("POST", "/pl/api/v1/pleroma/scrobble") if auth == "Bearer AT" => ok(r#"{"id": "2"}"#),
        _ => (404, vec![], "{}".into()),
    }
}

fn serve(fake: Arc<Mutex<Fake>>) -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut buf = vec![];
            let mut chunk = [0u8; 4096];
            let head_end = loop {
                if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break i + 4;
                }
                match s.read(&mut chunk) {
                    Ok(0) | Err(_) => break buf.len(),
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            };
            let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
            let header = |name: &str| {
                head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string())).unwrap_or_default()
            };
            let length: usize = header("content-length").parse().unwrap_or(0);
            while buf.len() < head_end + length {
                match s.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let body = String::from_utf8_lossy(&buf[head_end..]).into_owned();
            let mut first = head.split_whitespace();
            let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
            let auth = header("authorization");
            let (status, headers, reply) = {
                let mut f = fake.lock().unwrap();
                f.asked.push((method.clone(), path.clone(), body.clone(), auth.clone()));
                answer(&mut f, &method, &path, &body, &auth)
            };
            let extra: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n", reply.len());
            let _ = s.write_all(reply.as_bytes());
        }
    });
    port
}

fn song(dir: &Path, n: usize, title: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=3", 300 + 50 * n);
    let meta = [format!("title={title}"), "artist=Lantern".to_string(), "album=Harbour".to_string(), format!("track={}", n + 1)];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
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

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
    settle(ctx, p);
}

/// Clicks the last `text` drawn (a window is drawn over the page).
fn click_text(ctx: &egui::Context, p: &mut Player, text: &str) {
    let t = settle(ctx, p);
    let at = t.iter().rev().find(|(s, r)| s == text && r.bottom() < H).map(|(_, r)| r.center()).unwrap_or_else(|| {
        let shown: Vec<&String> = t.iter().map(|(s, _)| s).collect();
        panic!("{text:?} is not shown: {shown:?}")
    });
    click(ctx, p, at);
}

fn wait(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn texts(ctx: &egui::Context, p: &mut Player) -> Vec<String> {
    settle(ctx, p).into_iter().map(|(s, _)| s).collect()
}

fn shows(ctx: &egui::Context, p: &mut Player, text: &str) -> bool {
    texts(ctx, p).iter().any(|t| t.contains(text))
}

fn choose(ctx: &egui::Context, p: &mut Player, label: &str, server: &str) {
    click_text(ctx, p, label);
    p.scrobble.add.as_mut().unwrap().server = server.to_string();
}

#[test]
fn scrobbling_28_signs_in_sends_waits_and_shows_history() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-scrobble28-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::dspchain::COMPONENTS_ENV, tmp.join("components"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
    std::env::set_var(realhires::librarydata::LOCAL_ENV, tmp.join("library-data.json"));
    std::env::set_var(sc::ENV, tmp.join("scrobbling.json"));
    std::env::set_var(sc::GAP_ENV, "0");

    let fake = Arc::new(Mutex::new(Fake { lb_status: 200, ..Default::default() }));
    let port = serve(fake.clone());
    let base = format!("http://127.0.0.1:{port}");
    let music = tmp.join("music");
    let one = song(&music, 0, "Song 1");
    let two = song(&music, 1, "Song 2");

    let ctx = egui::Context::default();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(&ctx, cfg, vec![]);
    wait(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 2 && !p.library_updating());
    assert!(p.scrobble.book.accounts.is_empty());

    // ---- Settings → Scrobbling, with no service yet
    p.go(Page::Settings);
    p.settings_group = crate::pages::settings_tab_of("Scrobbling");
    let t = texts(&ctx, &mut p);
    for want in ["Send the songs I listen to to my listening services", "Show the song playing now on my services", "Your Services", "Add a Service…"] {
        assert!(t.iter().any(|s| s == want), "{want:?} is not shown: {t:?}");
    }
    assert!(t.iter().any(|s| s.starts_with("No service yet.")));

    // ---- a server like ListenBrainz: a wrong token is refused, the right one signs in
    click_text(&ctx, &mut p, "Add a Service…");
    assert!(shows(&ctx, &mut p, "Add a Listening Service"));
    choose(&ctx, &mut p, "Another server that works like ListenBrainz (Maloja, Koito…)", &format!("{base}/lb/"));
    p.scrobble.add.as_mut().unwrap().token = "BAD".into();
    click_text(&ctx, &mut p, "Sign In");
    wait(&ctx, &mut p, "the wrong token's answer", |p| p.scrobble.add.as_ref().is_some_and(|w| !w.busy && w.message.is_some()));
    assert!(shows(&ctx, &mut p, "Could not sign in: the token is not valid."));
    p.scrobble.add.as_mut().unwrap().token = "GOOD".into();
    click_text(&ctx, &mut p, "Sign In");
    wait(&ctx, &mut p, "the ListenBrainz sign-in", |p| p.scrobble.book.accounts.len() == 1);
    assert!(p.scrobble.add.is_none(), "the window closes");
    let lb = p.scrobble.book.accounts[0].clone();
    assert_eq!((lb.user.as_str(), lb.session.as_str(), lb.service_name()), ("lb user", "GOOD", "127.0.0.1".to_string()));
    assert!(shows(&ctx, &mut p, "Signed in to 127.0.0.1 as lb user."), "the foot of the sidebar says so");

    // ---- a server like Last.fm: its page opens in the browser, and the app asks until allowed
    click_text(&ctx, &mut p, "Add a Service…");
    choose(&ctx, &mut p, "Another server that works like Last.fm (GNU FM)", &format!("{base}/fm/2.0/"));
    click_text(&ctx, &mut p, "Sign In in the Browser");
    wait(&ctx, &mut p, "the browser page", |p| p.scrobble.add.as_ref().is_some_and(|w| w.waiting()));
    let opened = crate::web::fake::opened();
    let page = opened.last().unwrap();
    assert!(page.starts_with(&format!("{base}/api/auth/?api_key=")) && page.ends_with("&token=TOK"), "{page}");
    assert!(shows(&ctx, &mut p, "Waiting for you to allow Universal Music Player in your browser…"));
    wait(&ctx, &mut p, "the Last.fm-like sign-in", |p| p.scrobble.book.accounts.len() == 2);
    assert!(fake.lock().unwrap().sessions >= 3, "asked again until the user allowed it");
    let fm = p.scrobble.book.accounts[1].clone();
    assert_eq!((fm.user.as_str(), fm.session.as_str()), ("fm user", "SK"));

    // ---- Pleroma: the server's page gives a code to copy
    click_text(&ctx, &mut p, "Add a Service…");
    choose(&ctx, &mut p, "Pleroma", &format!("{base}/pl"));
    click_text(&ctx, &mut p, "Open the Sign-In Page");
    wait(&ctx, &mut p, "the Pleroma page", |p| p.scrobble.add.as_ref().is_some_and(|w| w.asks_code()));
    assert!(crate::web::fake::opened().last().unwrap().starts_with(&format!("{base}/pl/oauth/authorize?client_id=CID&")));
    p.scrobble.add.as_mut().unwrap().code = "CODE".into();
    click_text(&ctx, &mut p, "Sign In");
    wait(&ctx, &mut p, "the Pleroma sign-in", |p| p.scrobble.book.accounts.len() == 3);
    let pl = p.scrobble.book.accounts[2].clone();
    assert_eq!((pl.user.as_str(), pl.user_id.as_str(), pl.session.as_str()), ("pl user", "7", "AT"));

    // ---- now playing, and two counted plays reach every service
    let t0 = 1_765_180_000.0;
    p.scrobble_started(&one);
    p.scrobble_play(&one, t0);
    p.scrobble_play(&two, t0 + 200.0);
    p.scrobble_play(&two, t0 + 200.0); // never twice
    wait(&ctx, &mut p, "the plays to be sent", |p| p.scrobble.book.waiting() == 0 && !p.scrobble.busy());
    {
        let f = fake.lock().unwrap();
        let posts: Vec<&(String, String, String, String)> = f.asked.iter().filter(|r| r.0 == "POST").collect();
        assert!(posts.iter().any(|r| r.1 == "/lb/1/submit-listens" && r.2.contains("\"playing_now\"") && r.3 == "Token GOOD"));
        assert!(posts.iter().any(|r| r.1 == "/lb/1/submit-listens" && r.2.contains("\"import\"") && r.2.contains("\"listened_at\":1765180200")));
        assert!(posts.iter().any(|r| r.2.contains("method=track.updateNowPlaying")));
        assert!(posts.iter().any(|r| r.2.contains("method=track.scrobble") && r.2.contains("track%5B1%5D=Song+2") && r.2.contains("sk=SK")));
        assert_eq!(posts.iter().filter(|r| r.1 == "/pl/api/v1/pleroma/scrobble").count(), 2, "Pleroma: one play per request");
        for r in &f.asked {
            assert!(!r.1.contains(".flac") && !r.2.contains(".flac") && !r.2.contains("music"), "a path or file name was sent: {r:?}");
        }
    }
    assert!(p.scrobble.book.accounts.iter().all(|a| a.sent == 2), "{:?}", p.scrobble.book.accounts.iter().map(|a| a.sent).collect::<Vec<_>>());
    assert!(shows(&ctx, &mut p, "Every play is sent (2 so far)."));

    // ---- a busy service keeps the play and gets it later (Retry-After: 1)
    fake.lock().unwrap().lb_status = 503;
    p.scrobble_play(&one, t0 + 400.0);
    wait(&ctx, &mut p, "the busy answer", |p| !p.scrobble.book.accounts[0].last_error.is_empty());
    assert_eq!(p.scrobble.book.accounts[0].queue.len(), 1);
    assert!(shows(&ctx, &mut p, "1 plays waiting; the last try failed"), "{:?}", texts(&ctx, &mut p));
    fake.lock().unwrap().lb_status = 200;
    wait(&ctx, &mut p, "the play sent later", |p| p.scrobble.book.accounts[0].queue.is_empty());
    assert_eq!(p.scrobble.book.accounts[0].sent, 3);

    // ---- 2.38.2: a play the service refuses is dropped alone, not with all it is sent with
    fake.lock().unwrap().lb_status = 503;
    p.scrobble_play(&one, t0 + 450.0);
    wait(&ctx, &mut p, "the busy answer again", |p| !p.scrobble.book.accounts[0].last_error.is_empty());
    for (k, song) in [&one, &one, &two, &one, &one].into_iter().enumerate() {
        p.scrobble_play(song, t0 + 460.0 + k as f64);
    }
    {
        let mut f = fake.lock().unwrap();
        (f.lb_status, f.lb_refuses) = (200, "Song 2".into());
    }
    wait(&ctx, &mut p, "the plays around the refused one", |p| p.scrobble.book.accounts[0].queue.is_empty() && !p.scrobble.busy());
    assert_eq!(p.scrobble.book.accounts[0].sent, 8, "five of the six plays arrived");
    fake.lock().unwrap().lb_refuses.clear();

    // ---- a refused sign-in: the foot of the sidebar asks to sign in again; the plays wait
    fake.lock().unwrap().lb_status = 401;
    p.scrobble_play(&two, t0 + 600.0);
    wait(&ctx, &mut p, "the refused sign-in", |p| p.scrobble.book.accounts[0].signed_out);
    p.go(Page::Library);
    click_text(&ctx, &mut p, "Sign in to 127.0.0.1 again to send your plays");
    assert_eq!(p.page, Page::Settings, "the row opens Settings → Scrobbling");
    assert!(shows(&ctx, &mut p, "It no longer accepts the sign-in: sign in again to send your plays (1 waiting)."));
    fake.lock().unwrap().lb_status = 200;
    p.open_add_service(Some(lb.id.clone()));
    assert!(shows(&ctx, &mut p, "Sign in to 127.0.0.1 again."));
    p.scrobble.add.as_mut().unwrap().token = "GOOD".into();
    click_text(&ctx, &mut p, "Sign In");
    wait(&ctx, &mut p, "the play after signing in again", |p| !p.scrobble.book.accounts[0].signed_out && p.scrobble.book.accounts[0].queue.is_empty());
    assert_eq!(p.scrobble.book.accounts.len(), 3, "signing in again keeps one account");
    assert_eq!(p.scrobble.book.accounts[0].sent, 9);

    // ---- Listening History from Your Stats: the latest plays, top artists and songs
    p.go(Page::Stats);
    click_text(&ctx, &mut p, "Listening History…");
    wait(&ctx, &mut p, "the history", |p| shows_now(p));
    let t = texts(&ctx, &mut p);
    for want in ["Listening History", "77 plays in all", "Played Lately", "Top Artists", "Top Songs", "Song 1 — Lantern · Harbour", "Faraway — Nobody", "Song 2 — Lantern", "12 plays"] {
        assert!(t.iter().any(|s| s == want), "{want:?} is not shown: {t:?}");
    }
    assert!(fake.lock().unwrap().asked.iter().any(|r| r.1.contains("range=month&count=50")));
    p.scrobble.history.as_mut().unwrap().period = Period::Year;
    wait(&ctx, &mut p, "the year's lists", |_| fake.lock().unwrap().asked.iter().any(|r| r.1.contains("range=year")));
    // Play beside a song of the library plays it (Song 2 in Top Songs; Faraway has none)
    wait(&ctx, &mut p, "the year's answer", |p| p.scrobble.history.as_ref().is_some_and(|h| !h.loading()));
    settle(&ctx, &mut p);
    let hits = p.scrobble.history.as_ref().unwrap().play_hits.clone();
    assert_eq!(hits.iter().map(|(path, _)| path.clone()).collect::<Vec<_>>(), vec![one.clone(), two.clone()], "Song 1 played lately, Song 2 on top");
    click(&ctx, &mut p, hits[1].1.center());
    wait(&ctx, &mut p, "Song 2 to play", |p| p.now.as_ref().is_some_and(|n| n.path == two));
    // an artist of the library opens its page
    click_text(&ctx, &mut p, "Lantern");
    assert_eq!(p.page, Page::Group("artists", "Lantern".into()));
    assert!(p.scrobble.history.is_none());
    // Pleroma lists only the latest plays
    p.open_listening_history(Some(pl.id.clone()));
    wait(&ctx, &mut p, "Pleroma's history", |p| shows_now(p));
    let t = texts(&ctx, &mut p);
    assert!(t.iter().any(|s| s == "Song 1 — Lantern · Harbour") && !t.iter().any(|s| s == "Top Artists"), "{t:?}");
    p.scrobble.history = None;

    // ---- Remove asks first; the file keeps everything
    p.open_scrobbling_settings();
    click_text(&ctx, &mut p, "Remove…");
    assert!(shows(&ctx, &mut p, "Remove it?"));
    click_text(&ctx, &mut p, "Remove");
    assert_eq!(p.scrobble.book.accounts.len(), 2);
    assert!(p.scrobble.book.accounts.iter().all(|a| a.id != pl.id), "the last one listed was removed");
    assert_eq!(Book::load(&tmp.join("scrobbling.json")), p.scrobble.book);

    // ---- with sending off, nothing is queued; Turn Off stops one service
    let mut cfg = p.scanner.cfg.clone();
    cfg.scrobble = false;
    p.scanner.apply_settings(cfg.clone());
    p.scrobble_play(&one, t0 + 900.0);
    assert_eq!(p.scrobble.book.waiting(), 0);
    cfg.scrobble = true;
    p.scanner.apply_settings(cfg);
    click_text(&ctx, &mut p, "Turn Off");
    assert!(!p.scrobble.book.accounts[1].enabled);
    assert!(shows(&ctx, &mut p, "Turned off: nothing is sent to it."));
    let before = p.scrobble.book.accounts[1].queue.len();
    p.scrobble_play(&one, t0 + 1000.0);
    assert_eq!(p.scrobble.book.accounts[1].queue.len(), before, "a service that is off takes no plays");

    std::env::remove_var(sc::ENV);
    std::env::remove_var(sc::GAP_ENV);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Whether the history window has an answer to show.
fn shows_now(p: &Player) -> bool {
    p.scrobble.history.as_ref().is_some_and(|h| h.has_answer())
}
