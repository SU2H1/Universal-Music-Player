//! 2.8 item 15 in the egui player (the test; Rust app only), headlessly in a 1024 x 768 window
//! like the CI runners' screens, against a fake GitHub on 127.0.0.1: at the start the app asks
//! once (not when the setting is off) and says "Version X is out" in a pop-up over the app (2.51;
//! a row at the foot of the sidebar until then) with What's new; Later, × and Esc close it until
//! the next start, Skip this version until a newer one; Check for Updates… (on the Updates
//! settings page, 2.9: no longer also under About) asks at once, says when this is the latest version and honours GitHub's Retry-After; Update now
//! downloads the package for this computer, refuses one whose SHA-256 differs, unpacks it beside
//! a copy of the app (`$REALHIRES_UPDATE_TARGET`) and hands the plan to the helper, whose swap
//! the test runs itself; the next start says that the update was installed.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::update as up;
use realhires::{i18n, musiclib, playerstate};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// The fake GitHub: what `/latest` answers (status, extra headers, body), the packages, and the
/// requests it got.
#[derive(Default)]
struct Fake {
    latest: (u16, Vec<(String, String)>, String),
    files: Vec<(String, Vec<u8>)>,
    asked: Vec<String>,
}

fn serve(fake: Arc<Mutex<Fake>>) -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut buf = vec![];
            let mut chunk = [0u8; 1024];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match s.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let path = String::from_utf8_lossy(&buf).split_whitespace().nth(1).unwrap_or("").to_string();
            let (status, headers, body) = {
                let mut f = fake.lock().unwrap();
                f.asked.push(path.clone());
                if path == "/latest" {
                    (f.latest.0, f.latest.1.clone(), f.latest.2.clone().into_bytes())
                } else {
                    match f.files.iter().find(|(n, _)| path == format!("/pkg/{n}")) {
                        Some((_, data)) => (200, vec![], data.clone()),
                        None => (404, vec![], vec![]),
                    }
                }
            };
            let extra: String = headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n", body.len());
            let _ = s.write_all(&body);
        }
    });
    port
}

/// GitHub's answer for a release of `version` with one package for this computer.
fn release(port: u16, version: &str, package: Option<(&str, u64, &str)>) -> String {
    let assets = match package {
        Some((name, size, sha)) => format!(
            r#"[{{"name": "{name}", "size": {size}, "digest": "sha256:{sha}", "browser_download_url": "http://127.0.0.1:{port}/pkg/{name}"}}]"#
        ),
        None => "[]".into(),
    };
    let body = format!("## What's new in {version}\n\n**Faster** start, and a fix.\n\n## Download\n\nPick one.");
    let body = realhires::json::dumps(&realhires::json::Value::Str(body), realhires::json::Style::PRETTY);
    format!(r#"{{"tag_name": "v{version}", "html_url": "https://github.com/SU2H1/Universal-Music-Player/releases/tag/v{version}", "body": {body}, "assets": {assets}}}"#)
}

fn isolate(tmp: &std::path::Path, port: u16) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(up::URL_ENV, format!("http://127.0.0.1:{port}/latest"));
    std::env::remove_var(up::TARGET_ENV);
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
    run_sized(ctx, p, vec2(W, H), events)
}

fn run_sized(ctx: &egui::Context, p: &mut Player, size: egui::Vec2, events: Vec<Event>) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), events, ..Default::default() };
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
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

fn has(texts: &[(String, Rect)], text: &str) -> bool {
    texts.iter().any(|(t, _)| t == text)
}

fn last(texts: &[(String, Rect)], text: &str) -> Pos2 {
    let found = texts.iter().rev().find(|(t, _)| t == text).map(|(_, r)| r.center());
    found.unwrap_or_else(|| panic!("no {text:?} in {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()))
}

fn button(ctx: &egui::Context, p: &mut Player, text: &str) {
    let t = settle(ctx, p);
    click(ctx, p, last(&t, text));
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A start of the app: the check at the start has answered (when it asks).
fn start(ctx: &egui::Context, cfg: &Settings) -> Player {
    let mut p = Player::new(ctx, cfg.clone(), vec![]);
    run_until(ctx, &mut p, "the start", |p| !p.library_updating());
    settle(ctx, &mut p);
    run_until(ctx, &mut p, "the check", |p| !p.updates.checking());
    p
}

fn key(ctx: &egui::Context, p: &mut Player, key: egui::Key) {
    for pressed in [true, false] {
        run(ctx, p, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    }
}

/// Whether the row at the foot of the sidebar is there.
fn row(p: &Player) -> bool {
    p.job_hits.rows.iter().any(|r| r.0 == crate::jobs::JobKind::Update)
}

fn asked(fake: &Arc<Mutex<Fake>>, path: &str) -> usize {
    fake.lock().unwrap().asked.iter().filter(|a| *a == path).count()
}

/// The fake copy of the app the update replaces, and the package of the new version.
fn copies(tmp: &std::path::Path) -> (up::Target, std::path::PathBuf) {
    let kind = if cfg!(target_os = "macos") { up::Kind::Bundle } else { up::Kind::Folder };
    let target = match kind {
        up::Kind::Bundle => tmp.join("Applications").join("Universal Music Player.app"),
        up::Kind::Folder | up::Kind::Installer => tmp.join("UniversalMusicPlayer"),
    };
    let exe_dir = if kind == up::Kind::Bundle { target.join("Contents").join("MacOS") } else { target.clone() };
    std::fs::create_dir_all(exe_dir.join("ffmpeg")).unwrap();
    std::fs::write(exe_dir.join(up::APP_EXE), "old app").unwrap();
    std::fs::write(exe_dir.join("ffmpeg").join("ffmpeg"), "old ffmpeg").unwrap();
    let top = tmp.join("build").join(up::PACKAGE_DIR);
    let new_dir = if kind == up::Kind::Bundle { top.join(up::PACKAGE_APP).join("Contents").join("MacOS") } else { top.clone() };
    std::fs::create_dir_all(new_dir.join("ffmpeg")).unwrap();
    std::fs::write(new_dir.join(up::APP_EXE), "new app").unwrap();
    std::fs::write(new_dir.join("ffmpeg").join("ffmpeg"), "new ffmpeg").unwrap();
    std::fs::write(top.join("README.txt"), "read me").unwrap();
    let platform = realhires::addonindex::platform().unwrap_or("linux-x64");
    let archive = tmp.join(up::package_name("99.0.0", platform).unwrap());
    up::pack(&top, &archive).unwrap();
    (up::Target { path: target, kind }, archive)
}

#[test]
fn updates_28_notice_window_check_skip_and_update_now() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let fake = Arc::new(Mutex::new(Fake::default()));
    let port = serve(fake.clone());
    let tmp = std::env::temp_dir().join(format!("rhr-updates28-{}", std::process::id()));
    isolate(&tmp, port);
    fake.lock().unwrap().latest = (200, vec![], release(port, "99.0.0", None));
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    assert!(cfg.check_updates, "on by default");
    let ctx = egui::Context::default();

    // ---- the start asks once and says that 99.0.0 is out
    let mut p = start(&ctx, &cfg);
    assert_eq!(asked(&fake, "/latest"), 1);
    let t = settle(&ctx, &mut p);
    // 2.51: in a pop-up in the middle of the window, not in a row at the foot of the sidebar
    for text in ["Version 99.0.0 is out", "What's new", "Faster start, and a fix.", "Update now", "Later", "Skip this version", "Release page"] {
        assert!(has(&t, text), "{text:?} in the pop-up");
    }
    assert!(has(&t, &format!("You have version {}.", realhires::VERSION)));
    assert!(!row(&p), "no row at the foot of the sidebar");
    let heading = last(&t, "Version 99.0.0 is out");
    assert!((W * 0.2..W * 0.6).contains(&heading.x) && (H * 0.1..H * 0.6).contains(&heading.y), "in the middle: {heading:?}");
    // the app under it takes no clicks until it is answered
    let page = p.page.clone();
    click(&ctx, &mut p, last(&t, "Settings"));
    assert!(p.page == page && has(&settle(&ctx, &mut p), "Update now"));
    assert!(!t.iter().any(|(s, _)| s.contains("Pick one")), "only the What's new section");
    // Later: gone until the next start
    button(&ctx, &mut p, "Later");
    let t = settle(&ctx, &mut p);
    assert!(!p.updates.window && !has(&t, "Version 99.0.0 is out"));
    assert_eq!(up::skipped(), "");
    drop(p);

    // ---- the next start says it again; Esc is Later (closebuttons.rs clicks the ×)
    let mut p = start(&ctx, &cfg);
    assert_eq!(asked(&fake, "/latest"), 2);
    assert!(has(&settle(&ctx, &mut p), "Version 99.0.0 is out"));
    // it waits while a window is open, a text box is typed in, or the full-screen player is on
    p.updates.notice = false;
    settle(&ctx, &mut p);
    p.eq_open = true;
    settle(&ctx, &mut p);
    p.updates.notice = true;
    assert!(!has(&settle(&ctx, &mut p), "Version 99.0.0 is out"), "under the Equalizer window's nose");
    p.eq_open = false;
    ctx.memory_mut(|m| m.request_focus(egui::Id::new("player-search")));
    assert!(!has(&settle(&ctx, &mut p), "Version 99.0.0 is out"), "while something is typed");
    ctx.memory_mut(|m| m.surrender_focus(egui::Id::new("player-search")));
    assert!(has(&settle(&ctx, &mut p), "Version 99.0.0 is out"), "once nothing is in the way");
    key(&ctx, &mut p, egui::Key::Escape);
    assert!(!has(&settle(&ctx, &mut p), "Version 99.0.0 is out") && !p.updates.notice);
    // the phone layout keeps its row in the menu, and no pop-up covers it
    p.updates.notice = true;
    let phone = vec2(412.0, 915.0);
    for _ in 0..4 {
        run_sized(&ctx, &mut p, phone, vec![]);
    }
    assert!(!has(&run_sized(&ctx, &mut p, phone, vec![]), "Update now"));
    assert!(p.jobs().iter().any(|j| j.kind == crate::jobs::JobKind::Update && j.text == "Version 99.0.0 is out"));
    p.updates.notice = false;
    settle(&ctx, &mut p);

    // ---- Check for Updates… on the Updates page asks at once; Skip this version
    // (2.9: the user asked to remove the second one under About)
    p.go(Page::Settings);
    settle(&ctx, &mut p);
    assert!(!p.about_buttons.iter().any(|(n, _)| *n == "Check for Updates…"), "not under About any more");
    p.settings_group = crate::pages::settings_tab_of("Updates");
    button(&ctx, &mut p, "Check for Updates…");
    run_until(&ctx, &mut p, "the check by hand", |p| !p.updates.checking());
    assert_eq!(asked(&fake, "/latest"), 3);
    let t = settle(&ctx, &mut p);
    assert!(p.updates.window && has(&t, "Skip this version"));
    button(&ctx, &mut p, "Skip this version");
    assert_eq!(up::skipped(), "99.0.0");
    drop(p);
    // the next start asks but says nothing of a skipped version
    let mut p = start(&ctx, &cfg);
    assert_eq!(asked(&fake, "/latest"), 4);
    assert!(!has(&settle(&ctx, &mut p), "Version 99.0.0 is out"));
    drop(p);

    // ---- the setting off: nothing is asked at the start; the Updates settings page
    let mut off = cfg.clone();
    off.check_updates = false;
    let mut p = start(&ctx, &off);
    assert_eq!(asked(&fake, "/latest"), 4, "nothing asked with the setting off");
    p.go(Page::Settings);
    p.settings_group = crate::pages::settings_tab_of("Updates");
    let t = settle(&ctx, &mut p);
    for text in ["Updates", "Check for updates when the app starts", &format!("You have version {}.", realhires::VERSION)] {
        assert!(has(&t, text), "{text:?} on the Updates page");
    }

    // ---- this version is the latest
    fake.lock().unwrap().latest = (200, vec![], release(port, realhires::VERSION, None));
    p.check_updates_now();
    run_until(&ctx, &mut p, "the check", |p| !p.updates.checking());
    let t = settle(&ctx, &mut p);
    assert!(has(&t, &format!("You have the latest version ({}).", realhires::VERSION)));
    assert!(has(&t, "Check again") && !has(&t, "Update now"));

    // ---- GitHub asks to wait: said, and the next check waits without asking
    fake.lock().unwrap().latest = (429, vec![("Retry-After".into(), "120".into())], String::new());
    button(&ctx, &mut p, "Check again");
    run_until(&ctx, &mut p, "the check", |p| !p.updates.checking());
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "GitHub asks to wait about 2 min before the next check."), "{:?}", p.updates.message);
    let before = asked(&fake, "/latest");
    button(&ctx, &mut p, "Check again");
    settle(&ctx, &mut p);
    assert_eq!(asked(&fake, "/latest"), before, "not asked again before the time GitHub gave");
    drop(p);

    // ---- Update now: a package whose SHA-256 differs is refused and nothing is changed
    let (target, archive) = copies(&tmp);
    std::env::set_var(up::TARGET_ENV, &target.path);
    let data = std::fs::read(&archive).unwrap();
    let name = archive.file_name().unwrap().to_string_lossy().into_owned();
    let sha = realhires::addonindex::sha256_hex(&data);
    {
        let mut f = fake.lock().unwrap();
        f.files = vec![(name.clone(), data.clone())];
        f.latest = (200, vec![], release(port, "99.0.0", Some((&name, data.len() as u64, &"0".repeat(64)))));
    }
    let mut p = start(&ctx, &off);
    p.check_updates_now();
    run_until(&ctx, &mut p, "the check", |p| !p.updates.checking());
    button(&ctx, &mut p, "Update now");
    run_until(&ctx, &mut p, "the download", |p| !p.updates.downloading());
    let t = settle(&ctx, &mut p);
    let refused = format!("Version 99.0.0 could not be downloaded: {}.", up::WRONG_HASH);
    assert!(has(&t, &refused), "{:?}", p.updates.message);
    assert!(p.updates.ready.is_none() && !up::staging(&target).exists(), "nothing is left");
    let exe = |t: &up::Target| match t.kind {
        up::Kind::Bundle => t.path.join("Contents").join("MacOS").join(up::APP_EXE),
        up::Kind::Folder | up::Kind::Installer => t.path.join(up::APP_EXE),
    };
    assert_eq!(std::fs::read_to_string(exe(&target)).unwrap(), "old app");

    // ---- the same with the window closed meanwhile: the pop-up says why it failed (2.51)
    button(&ctx, &mut p, "Update now");
    p.update_later();
    run_until(&ctx, &mut p, "the download", |p| !p.updates.downloading());
    let t = settle(&ctx, &mut p);
    assert!(!p.updates.window && has(&t, "Version 99.0.0 is out") && has(&t, &refused), "{:?}", p.updates.message);
    button(&ctx, &mut p, "Later");

    // ---- the right package: downloaded, checked, unpacked beside the copy, the plan handed over
    fake.lock().unwrap().latest = (200, vec![], release(port, "99.0.0", Some((&name, data.len() as u64, &sha))));
    p.check_updates_now();
    run_until(&ctx, &mut p, "the check", |p| !p.updates.checking());
    button(&ctx, &mut p, "Update now");
    run_until(&ctx, &mut p, "the download", |p| !p.updates.downloading());
    let t = settle(&ctx, &mut p);
    let plan = p.updates.ready.clone().unwrap_or_else(|| panic!("the plan: {:?}", p.updates.message));
    assert!(has(&t, "Installing the update: the app closes and starts again."));
    assert_eq!(plan.target, target.path);
    assert_eq!(plan.version, "99.0.0");
    assert!(plan.start, "the helper starts the app again");
    assert!(plan.new.starts_with(up::staging(&target)), "unpacked beside the copy");
    assert_eq!(asked(&fake, &format!("/pkg/{name}")), 3);
    drop(p);
    // the helper's part (the app has closed): the copy is replaced where it is
    std::fs::write(&plan.lock, "").unwrap();
    assert_eq!(up::apply(&up::Plan { start: false, ..plan.clone() }), 0);
    assert_eq!(std::fs::read_to_string(exe(&target)).unwrap(), "new app");

    // ---- the next start says so and cleans up; × hides it
    let mut p = start(&ctx, &off);
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Updated to version 99.0.0."), "how the update went");
    assert!(!up::staging(&target).exists(), "what the update left is deleted");
    let x = p.job_hits.rows.iter().find(|r| r.0 == crate::jobs::JobKind::Update).and_then(|r| r.2).expect("the row's ×");
    click(&ctx, &mut p, x.center());
    assert!(!has(&settle(&ctx, &mut p), "Updated to version 99.0.0."));
    drop(p);

    std::env::remove_var(up::URL_ENV);
    std::env::remove_var(up::TARGET_ENV);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.25 (issue #13 item 29): several versions came out since this one. The pop-up says how
/// many and lists every missed version (the newest picked at first) with the What's
/// new of each version the choice brings, and Update to X installs the one picked.
#[test]
fn updates_225_every_missed_version_to_choose_from() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let fake = Arc::new(Mutex::new(Fake::default()));
    let port = serve(fake.clone());
    let tmp = std::env::temp_dir().join(format!("rhr-updates225-{}", std::process::id()));
    isolate(&tmp, port);
    let (target, archive) = copies(&tmp);
    std::env::set_var(up::TARGET_ENV, &target.path);
    let data = std::fs::read(&archive).unwrap();
    let platform = realhires::addonindex::platform().unwrap_or("linux-x64");
    let name = up::package_name("98.0.0", platform).unwrap();
    let sha = realhires::addonindex::sha256_hex(&data);
    {
        let mut f = fake.lock().unwrap();
        f.files = vec![(name.clone(), data.clone())];
        // GitHub's list: newest first, this version and an older one too
        f.latest = (
            200,
            vec![],
            format!(
                "[{}, {}, {}, {}, {}]",
                release(port, "99.0.0", None),
                release(port, "98.0.0", Some((&name, data.len() as u64, &sha))),
                release(port, "97.0.0", None),
                release(port, realhires::VERSION, None),
                release(port, "0.1.0", None),
            ),
        );
    }
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    let ctx = egui::Context::default();

    let mut p = start(&ctx, &cfg);
    let t = settle(&ctx, &mut p);
    for text in [
        "3 updates are out",
        "Choose the version to update to:",
        "99.0.0 (newest)",
        "98.0.0",
        "97.0.0",
        "Version 99.0.0",
        "Version 98.0.0",
        "Version 97.0.0",
        "Update to 99.0.0",
        "Skip these versions",
    ] {
        assert!(has(&t, text), "{text:?} in the pop-up");
    }
    assert!(!has(&t, "0.1.0") && !has(&t, realhires::VERSION), "only the versions that were missed");

    // ---- picking 98.0.0: its What's new and the older one's, not the newer one's
    click(&ctx, &mut p, last(&t, "98.0.0"));
    let t = settle(&ctx, &mut p);
    assert_eq!(p.updates.chosen.as_deref(), Some("98.0.0"));
    assert!(has(&t, "Update to 98.0.0") && has(&t, "Version 98.0.0") && has(&t, "Version 97.0.0"));
    assert!(!has(&t, "Version 99.0.0"), "99.0.0's changes are not brought by 98.0.0");

    // ---- Update to 98.0.0 downloads that version's package
    button(&ctx, &mut p, "Update to 98.0.0");
    run_until(&ctx, &mut p, "the download", |p| !p.updates.downloading());
    let plan = p.updates.ready.clone().unwrap_or_else(|| panic!("the plan: {:?}", p.updates.message));
    assert_eq!(plan.version, "98.0.0");
    assert_eq!(asked(&fake, &format!("/pkg/{name}")), 1);
    let _ = std::fs::remove_dir_all(&plan.staging);
    drop(p);

    // ---- Skip these versions: no notice until a newer one than 99.0.0
    let mut p = start(&ctx, &cfg);
    button(&ctx, &mut p, "Skip these versions");
    assert_eq!(up::skipped(), "99.0.0");
    drop(p);
    let mut p = start(&ctx, &cfg);
    assert!(!has(&settle(&ctx, &mut p), "3 updates are out"));
    drop(p);

    std::env::remove_var(up::URL_ENV);
    std::env::remove_var(up::TARGET_ENV);
    let _ = std::fs::remove_dir_all(&tmp);
}
