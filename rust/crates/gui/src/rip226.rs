//! 2.26 (issue #13 item 3): the Rip Audio CD window (`ripwin.rs`; the tests, Rust app only),
//! headlessly in a 1024 x 768 window like the CI runners' screens, with a simulated drive
//! whose disc has three tracks and which reads 6 samples early, a fake MusicBrainz that knows
//! the disc, a fake AccurateRip that lists the drive and the checksums of two of the tracks
//! (the third's are another pressing's) and a fake Cover Art Archive.  Reading the disc fills
//! in the names and the read offset; two of the tracks are ripped to FLAC into the library
//! folder with their tags and the cover, each row says what AccurateRip found, the library
//! takes the new files in, a read offset set by hand is kept for the drive, and Esc closes.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::cdrip::{self, ArCheck, ArSum, Toc, TocTrack};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate, probe};

use crate::player::Player;
use crate::ripwin::{Lookup, OffsetFrom, RowStatus, Stage};

fn isolate(tmp: &Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var("REALHIRES_LOGS", tmp.join("logs"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(realhires::musicbrainz::INTERVAL_ENV, "0");
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))), events, ..Default::default() };
    ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    run(ctx, p, vec![Event::PointerMoved(pos2(5.0, 763.0))]);
}

/// A few frames, so the window has its size after a change (egui measures it in the first
/// ones) and a button is clicked where it is drawn.
fn settle(ctx: &egui::Context, p: &mut Player) {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
}

/// Click the Rip button and wait for the rip.
fn rip(ctx: &egui::Context, p: &mut Player, what: &str) {
    settle(ctx, p);
    let at = p.rip_win.as_ref().unwrap().rip_rect.center();
    assert!(at.y < 768.0, "the Rip button is on the screen");
    click(ctx, p, at);
    let stage = p.rip_win.as_ref().unwrap().stage;
    assert!(matches!(stage, Stage::Ripping | Stage::Done), "the Rip button took the click: {stage:?}");
    run_until(ctx, p, what, |p| p.rip_win.as_ref().is_some_and(|w| w.stage == Stage::Done));
}

/// A fake web server on 127.0.0.1: the first route whose prefix the path starts with
/// answers; 404 for the rest.  Every request's path is recorded.
fn server(routes: Vec<(String, Vec<u8>)>) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let log = asked.clone();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let mut s = s;
            let mut req = vec![0u8; 16384];
            let n = s.read(&mut req).unwrap_or(0);
            let text = String::from_utf8_lossy(&req[..n]).into_owned();
            let path = text.split_whitespace().nth(1).unwrap_or("").to_string();
            log.lock().unwrap().push(path.clone());
            let (status, body) = match routes.iter().find(|(p, _)| path.starts_with(p.as_str())) {
                Some((_, b)) => ("200 OK", b.clone()),
                None => ("404 Not Found", b"{\"error\": \"Not Found\"}".to_vec()),
            };
            let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
    });
    (format!("http://{addr}"), asked)
}

/// A simulated disc: three tracks, a drive that reads 6 samples early.
fn disc(dir: &Path) -> (Toc, Vec<u32>) {
    std::fs::create_dir_all(dir).unwrap();
    let toc = Toc::new(
        vec![
            TocTrack { number: 1, start: 0, audio: true },
            TocTrack { number: 2, start: 40, audio: true },
            TocTrack { number: 3, start: 65, audio: true },
        ],
        110,
    )
    .unwrap();
    let mut x = 0x9e37_79b9u32;
    let truth: Vec<u32> = (0..110 * 588)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x & 0x0fff_0fff // quiet noise
        })
        .collect();
    let raw: Vec<u8> = (0..truth.len()).flat_map(|j| if j >= 6 { truth[j - 6] } else { 0 }.to_le_bytes()).collect();
    std::fs::write(dir.join("disc.toc"), toc.to_cdtoc()).unwrap();
    std::fs::write(dir.join("disc.pcm"), raw).unwrap();
    std::fs::write(dir.join("drive.txt"), "DESKDRV\nCD-ROM DESK-26\n").unwrap();
    (toc, truth)
}

fn png() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(16, 16, image::Rgb([200, 40, 90]));
    let mut out = std::io::Cursor::new(vec![]);
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[test]
fn the_ripper_reads_looks_up_rips_and_checks_a_disc_226() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    if std::process::Command::new(probe::tool("ffmpeg")).arg("-version").output().is_err() {
        eprintln!("no FFmpeg: skipped");
        return;
    }
    let tmp = std::env::temp_dir().join(format!("rhr-rip226-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let drive_dir = tmp.join("drive");
    let (toc, truth) = disc(&drive_dir);
    std::env::set_var(cdrip::SIM_ENV, &drive_dir);

    // AccurateRip: the drive's offset, and the right checksums of tracks 1 and 3 only
    let id = toc.accuraterip();
    let mut dbar = id.bytes().to_vec();
    for k in 0..3 {
        let (s, e) = toc.span(k);
        let mut a = ArSum::new((e - s) * 588, k == 0, k == 2);
        a.add(&truth[s as usize * 588..e as usize * 588]);
        let v2 = a.finish().1;
        dbar.push(if k == 1 { 3 } else { 42 });
        dbar.extend_from_slice(&(if k == 1 { v2 ^ 1 } else { v2 }).to_le_bytes());
        dbar.extend_from_slice(&[0; 4]);
    }
    let mut drives = 6i16.to_le_bytes().to_vec();
    let mut name = b"DESKDRV - CD-ROM DESK-26".to_vec();
    name.resize(32, 0);
    drives.extend(name);
    drives.resize(69, 0);
    // MusicBrainz: the disc is the release's only CD
    let disc_id = toc.musicbrainz_id();
    let mbid = "11111111-2222-3333-4444-555555555555";
    let answer = format!(
        r#"{{"id": "{disc_id}", "releases": [{{"id": "{mbid}", "title": "Desk Album", "date": "2024-03-01", "country": "JP",
            "artist-credit": [{{"name": "Desk Band"}}], "release-group": {{"first-release-date": "2024-03-01"}},
            "media": [{{"position": 1, "format": "CD", "track-count": 3, "discs": [{{"id": "{disc_id}"}}],
              "tracks": [{{"position": 1, "title": "One"}}, {{"position": 2, "title": "Two"}}, {{"position": 3, "title": "Three"}}]}}]}}]}}"#
    );
    let ar_path = id.url("");
    let (url, asked) = server(vec![
        (ar_path, dbar),
        ("/accuraterip/DriveOffsets.bin".into(), drives),
        ("/ws/2/discid/".into(), answer.into_bytes()),
        (format!("/release/{mbid}/front"), png()),
    ]);
    std::env::set_var(cdrip::AR_SERVER_ENV, &url);
    std::env::set_var(realhires::coverart::SERVER_ENV, &url);

    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.musicbrainz_server = url.clone();
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| !p.library_updating());

    // ---- opened, the disc is read, looked up and its drive found in AccurateRip's list
    p.open_rip(&ctx);
    run_until(&ctx, &mut p, "the disc's names", |p| {
        p.rip_win.as_ref().is_some_and(|w| w.lookup == Lookup::Found && w.offset_from == OffsetFrom::List && w.checksums.is_some())
    });
    {
        let w = p.rip_win.as_ref().unwrap();
        assert_eq!(w.stage, Stage::Ready);
        assert_eq!(w.drives.len(), 1);
        assert_eq!(w.offset, 6);
        assert_eq!(w.info.album, "Desk Album");
        assert_eq!(w.info.album_artist, "Desk Band");
        assert_eq!(w.info.date, "2024-03-01");
        let titles: Vec<&str> = w.info.tracks.iter().map(|t| t.0.as_str()).collect();
        assert_eq!(titles, ["One", "Two", "Three"]);
        assert_eq!(Path::new(&w.folder), music.as_path(), "the library folder");
        assert_eq!(w.format, "FLAC");
        assert_eq!(w.status_line(), "3 tracks to rip to FLAC.");
    }
    // 2.30 (issue #13 1bj): the title fields share the window's width (a grid kept them two
    // characters wide while the right of the window stayed empty)
    settle(&ctx, &mut p);
    {
        let w = p.rip_win.as_ref().unwrap();
        assert_eq!(w.title_rects.len(), 3, "a title field per track");
        assert!(w.title_rects.iter().all(|r| r.width() > 250.0), "wide title fields: {:?}", w.title_rects);
    }
    // only the disc's ids went out
    for a in asked.lock().unwrap().iter() {
        assert!(a.starts_with("/accuraterip/") || a.starts_with("/ws/2/discid/"), "{a}");
    }

    // ---- the second track left out, the third renamed; Rip
    {
        let w = p.rip_win.as_mut().unwrap();
        w.on[1] = false;
        w.info.tracks[2].0 = "Three (Live)".into();
    }
    rip(&ctx, &mut p, "the rip");
    let folder = music.join("Desk Band").join("Desk Album");
    let one = folder.join("01 One.flac").to_string_lossy().into_owned();
    let three = folder.join("03 Three (Live).flac").to_string_lossy().into_owned();
    {
        let w = p.rip_win.as_ref().unwrap();
        match &w.status[0] {
            RowStatus::Ripped(r) => {
                assert_eq!(r.dst, one);
                assert_eq!(r.check, ArCheck::Accurate { confidence: 42, v2: true });
            }
            s => panic!("track 1: {s:?}"),
        }
        assert_eq!(w.status[1], RowStatus::Idle);
        match &w.status[2] {
            RowStatus::Ripped(r) => {
                assert_eq!(r.dst, three);
                assert_eq!(r.check, ArCheck::Accurate { confidence: 42, v2: true });
            }
            s => panic!("track 3: {s:?}"),
        }
        assert_eq!(w.status_line(), "2 tracks were ripped. AccurateRip confirms 2 of them.");
        assert_eq!(w.status_cell(0).0, "Accurate (42)");
    }
    for (path, title, n) in [(&one, "One", "1/3"), (&three, "Three (Live)", "3/3")] {
        let i = probe::probe(path).unwrap();
        assert_eq!(probe::tag(&i.tags, "title"), Some(title));
        assert_eq!(probe::tag(&i.tags, "artist"), Some("Desk Band"));
        assert_eq!(probe::tag(&i.tags, "album"), Some("Desk Album"));
        assert_eq!(probe::tag(&i.tags, "track").map(|t| t.split('/').next().unwrap().to_string()), Some(n[..1].to_string()));
        let c = realhires::covers::cover_source(&[path.to_string()]).expect("a cover");
        assert_eq!(c.kind, "embedded");
    }
    run_until(&ctx, &mut p, "the library taking the ripped songs in", |p| p.lib.tracks.len() == 2 && !p.library_updating());

    // ---- 2.30 (issue #13 1bk): Minimize puts the window away; the row at the foot of the
    // sidebar says what it did and opens it again
    settle(&ctx, &mut p);
    let at = p.rip_win.as_ref().unwrap().minimize_rect.center();
    click(&ctx, &mut p, at);
    assert!(p.rip_win.as_ref().is_some_and(|w| w.minimized), "minimized");
    settle(&ctx, &mut p);
    let row = p.jobs().into_iter().find(|j| j.kind == crate::jobs::JobKind::Rip).expect("the rip's row");
    assert_eq!(row.text, "Rip Audio CD: 2 tracks were ripped. AccurateRip confirms 2 of them.");
    let at = p.job_hits.rows.iter().find(|r| r.0 == crate::jobs::JobKind::Rip).map(|r| r.1.center()).expect("the row drawn");
    click(&ctx, &mut p, at);
    assert!(p.rip_win.as_ref().is_some_and(|w| !w.minimized), "opened again from its row");

    // ---- the second track ripped too: AccurateRip's checksum is another pressing's
    {
        let w = p.rip_win.as_mut().unwrap();
        w.on = vec![false, true, false];
    }
    rip(&ctx, &mut p, "the second rip");
    {
        let w = p.rip_win.as_ref().unwrap();
        match &w.status[1] {
            RowStatus::Ripped(r) => assert_eq!(r.check, ArCheck::NotAccurate { best: 3 }),
            s => panic!("track 2: {s:?}"),
        }
        assert_eq!(w.status_cell(1).0, "Not accurate");
        assert_eq!(w.status_line(), "1 track was ripped. AccurateRip confirms 0 of them.");
    }

    // ---- a read offset set by hand is kept for the drive and used when the disc is read again
    p.state.cd_offsets = vec![("DESKDRV - CD-ROM DESK-26".into(), 12)];
    p.save_state();
    assert_eq!(playerstate::load(None).cd_offsets, vec![("DESKDRV - CD-ROM DESK-26".to_string(), 12)]);
    settle(&ctx, &mut p);
    let at = p.rip_win.as_ref().unwrap().read_rect.center();
    click(&ctx, &mut p, at);
    run_until(&ctx, &mut p, "the disc read again", |p| p.rip_win.as_ref().is_some_and(|w| w.lookup == Lookup::Found));
    {
        let w = p.rip_win.as_ref().unwrap();
        assert_eq!((w.offset, w.offset_from.clone()), (12, OffsetFrom::Mine));
    }

    // ---- Esc closes it
    run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    run(&ctx, &mut p, vec![]);
    assert!(p.rip_win.is_none(), "Esc closes the window");

    std::env::remove_var(cdrip::SIM_ENV);
    std::env::remove_var(cdrip::AR_SERVER_ENV);
    std::env::remove_var(realhires::coverart::SERVER_ENV);
}
