//! 2.6 item 1s in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens, with a fake LRCLIB on 127.0.0.1.
//!
//! What runs in the background shows at the bottom left of the sidebar on every page: the
//! library update at start, then the Download synced lyrics window's download ("Getting
//! lyrics: 1 of 4" over a thin bar, with ×), which goes on when the window is closed and comes
//! back with a click on its row; "+1 more" when another job runs, opening a panel with each
//! job's bar and Cancel; a summary for a few seconds after the download ended.  Now Playing
//! says "Looking for lyrics…" while the playing song waits for its lookup (and, since 2.12.0,
//! nothing once LRCLIB had none).

use egui::{pos2, vec2, Event, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate, tr};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::jobs::JobKind;
use crate::player::{NpMode, Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

fn song(dir: &std::path::Path, n: usize, title: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{:02} {title}.flac", n)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=60", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Aurora Fields".to_string(), "album=Northern Lights".to_string(), format!("track={n}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// A fake LRCLIB: "Midnight Sun" has synced lyrics, every other song none; the song named in
/// `hold` gets its answer only once `hold` changes (so the test sees the download running).
fn fake_lrclib(hold: Arc<Mutex<String>>) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let hold = hold.clone();
            std::thread::spawn(move || {
                let mut req = vec![];
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&req).lines().next().unwrap_or("").to_string();
                let name = line.split("track_name=").nth(1).unwrap_or("").split(['&', ' ']).next().unwrap_or("").replace(['+'], " ").replace("%20", " ");
                let t0 = Instant::now();
                while !name.is_empty() && *hold.lock().unwrap() == name && t0.elapsed() < Duration::from_secs(60) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let (status, body) = if line.starts_with("GET /api/get?") && name == "Midnight Sun" {
                    (
                        "200 OK",
                        r#"{"id": 7, "trackName": "Midnight Sun", "artistName": "Aurora Fields", "albumName": "Northern Lights", "duration": 60.0, "instrumental": false, "plainLyrics": "Midnight sun", "syncedLyrics": "[00:00.50] Midnight sun"}"#,
                    )
                } else if line.starts_with("GET /api/search?") {
                    ("200 OK", "[]")
                } else {
                    ("404 Not Found", r#"{"message": "Failed to find specified track"}"#)
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    url
}

/// One frame of the 1024 x 768 window with these events: every text drawn and where.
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

fn click(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(true)]);
    run(ctx, p, vec![button(false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

fn at(texts: &[(String, Rect)], s: &str) -> Option<Rect> {
    texts.iter().find(|(t, _)| t == s).map(|(_, r)| *r)
}

/// The bottom row of the sidebar's area: its job, text and ×.
fn bottom(p: &Player) -> (JobKind, Rect, Option<Rect>) {
    *p.job_hits.rows.first().expect("the bottom row")
}

#[test]
fn jobs_26_lyrics_downloads_at_the_bottom_left_with_a_panel_and_looking_for_lyrics() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    let tmp = std::env::temp_dir().join(format!("rhr-jobs26-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(realhires::lyrics::INTERVAL_ENV, "0");
    let dir = tmp.join("Music").join("Northern Lights");
    let sun = song(&dir, 1, "Midnight Sun");
    let quiet = song(&dir, 2, "Quiet Field");
    let lake = song(&dir, 3, "Still Lake");
    let calm = song(&dir, 4, "Calm Water");
    let album = vec![sun.clone(), quiet.clone(), lake.clone(), calm.clone()];
    let hold = Arc::new(Mutex::new("Midnight Sun".to_string()));
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.lyrics_search = false;
    cfg.lyrics_server = fake_lrclib(hold.clone());
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);

    // ---- the library update at start is the first job, and can be stopped
    let jobs = p.jobs();
    assert_eq!(jobs[0].kind, JobKind::Library, "{jobs:?}");
    assert_eq!((jobs[0].text.as_str(), jobs[0].stop), ("Updating the library: looking for songs…", true));
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 4 && !p.library_updating());
    settle(&ctx, &mut p);
    assert!(p.jobs().is_empty() && p.job_hits.rows.is_empty(), "nothing runs: {:?}", p.jobs());
    let sidebar = p.layout_ui.sidebar_rect.expect("the sidebar");

    // ---- a song without lyrics playing, paused, on Now Playing: the centred cover, without
    // Get lyrics while the lyrics half is closed (2.11.1); the Lyrics button opens the half
    p.play_list(album.clone(), Some(&quiet), "Northern Lights");
    run_until(&ctx, &mut p, "the song", |p| p.now.as_ref().is_some_and(|n| n.path == quiet));
    if p.is_playing() {
        p.toggle_play();
    }
    p.go(Page::NowPlaying);
    let texts = settle(&ctx, &mut p);
    assert_eq!(p.np_mode(), NpMode::NoLyrics);
    assert!(at(&texts, "Get lyrics").is_none() && at(&texts, "No lyrics found").is_none());
    p.lyrics_button();
    let texts = settle(&ctx, &mut p);
    assert_eq!(p.np_mode(), NpMode::Halves);
    assert!(at(&texts, "Get lyrics").is_some(), "in the lyrics half");

    // ---- Get lyrics for the album (held at its first song): the row at the bottom left, and
    // the playing song, waiting for its turn, says "Looking for lyrics…"
    p.get_lyrics(album.clone());
    assert!(p.scanner.lyrics_win.as_ref().is_some_and(|w| w.running), "the download started at once");
    let texts = settle(&ctx, &mut p);
    let (kind, text, x) = bottom(&p);
    assert_eq!(kind, JobKind::Lyrics);
    assert_eq!(p.jobs()[0].text, "Getting lyrics: 0 of 4");
    let x = x.expect("its ×");
    assert!(sidebar.contains_rect(text) && sidebar.contains_rect(x) && text.right() <= x.left() + 1.0, "{text:?} {x:?} {sidebar:?}");
    assert!(at(&texts, "Getting lyrics: 0 of 4").is_some_and(|r| sidebar.contains_rect(r)));
    let looking = p.np_hits.get_lyrics.expect("the button");
    assert!(at(&texts, "Looking for lyrics…").is_some_and(|r| looking.contains_rect(r)), "the button says so");
    let before = p.scanner.lyrics_win.as_ref().unwrap().outcomes.len();
    click(&ctx, &mut p, looking.center());
    assert_eq!(p.scanner.lyrics_win.as_ref().unwrap().outcomes.len(), before, "greyed out: not asked twice");

    // ---- Close hides the window and the download goes on; a click on the row shows it again
    let texts = settle(&ctx, &mut p);
    let close = at(&texts, "Close").expect("the window's Close");
    click(&ctx, &mut p, close.center());
    let texts = settle(&ctx, &mut p);
    let w = p.scanner.lyrics_win.as_ref().expect("still there");
    assert!(w.hidden && w.running && p.scanner.confirm.is_none(), "hidden, not asked about, not stopped");
    assert!(at(&texts, "Download synced lyrics").is_none(), "the window is not drawn");
    assert!(!p.scanner.has_window(), "a hidden window does not count as open");
    p.go(Page::Library);
    settle(&ctx, &mut p);
    let (kind, text, _) = bottom(&p);
    assert_eq!(kind, JobKind::Lyrics, "on every page");
    click(&ctx, &mut p, text.center());
    let texts = settle(&ctx, &mut p);
    assert!(p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.hidden), "shown again");
    assert!(at(&texts, "Download synced lyrics").is_some());
    click(&ctx, &mut p, at(&texts, "Close").unwrap().center());
    assert!(p.scanner.lyrics_win.as_ref().is_some_and(|w| w.hidden && w.running));

    // ---- another job: "+1 more" opens the panel with each job's bar and Cancel
    p.moods.progress = Some((1, 4)); // (the mood analysis, as its thread reports it)
    let texts = settle(&ctx, &mut p);
    assert_eq!(bottom(&p).0, JobKind::Lyrics, "the lyrics before the moods");
    let more = p.job_hits.more.expect("+1 more");
    assert!(at(&texts, "+1 more").is_some_and(|r| more.contains_rect(r)) && sidebar.contains_rect(more), "{more:?}");
    assert!(more.bottom() <= text.top() + 1.0 || more.bottom() <= bottom(&p).1.top() + 1.0, "above the row");
    click(&ctx, &mut p, more.center());
    let texts = settle(&ctx, &mut p);
    let panel: Vec<_> = p.job_hits.rows[1..].to_vec();
    assert_eq!(panel.iter().map(|r| r.0).collect::<Vec<_>>(), [JobKind::Lyrics, JobKind::Moods], "the panel lists both");
    assert!(at(&texts, "Running in the background").is_some_and(|r| r.bottom() <= more.top() + 1.0), "above the area");
    assert!(at(&texts, "Analysing moods: 1 of 4 songs").is_some());
    let cancel = panel[1].2.expect("Cancel on the moods");
    assert!(panel.iter().all(|r| r.1.bottom() <= more.top() + 1.0 && r.2.is_some()));
    click(&ctx, &mut p, cancel.center());
    assert!(p.moods.stop.load(std::sync::atomic::Ordering::Relaxed), "Cancel stopped the mood analysis");
    settle(&ctx, &mut p);
    assert_eq!(p.job_hits.rows.len(), 3, "the panel stays open after Cancel");
    assert!(p.job_hits.rows[2].2.is_none(), "a stopped job has no Cancel");
    assert!(p.scanner.lyrics_win.as_ref().is_some_and(|w| w.running && !w.is_stopping()), "the lyrics go on");
    p.moods.progress = None;
    settle(&ctx, &mut p);
    assert!(p.job_hits.more.is_none() && p.job_hits.rows.len() == 1, "one job: no +1 more, no panel");

    // ---- the album's lyrics: one found, three not; the row says so for a few seconds, and Now
    // Playing's lyrics half says LRCLIB has none above Get lyrics
    hold.lock().unwrap().clear();
    run_until(&ctx, &mut p, "the album's lyrics", |p| p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running));
    let ended = Instant::now();
    settle(&ctx, &mut p);
    let (kind, _, x) = bottom(&p);
    assert_eq!((kind, x), (JobKind::Lyrics, None), "the summary has no ×");
    assert_eq!(p.jobs()[0].text, "Lyrics: 1 saved, 3 not found");
    p.go(Page::NowPlaying);
    let texts = settle(&ctx, &mut p);
    let none = at(&texts, "LRCLIB has no lyrics for this song.").expect("the half says LRCLIB has none");
    let get = p.np_hits.get_lyrics.expect("Get lyrics, for another try");
    assert!(none.bottom() <= get.top() && at(&texts, "Get lyrics").is_some_and(|r| get.contains_rect(r)));
    while !p.job_hits.rows.is_empty() {
        assert!(ended.elapsed() < Duration::from_secs(30), "the summary stays");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ended.elapsed() >= crate::app::LYRICS_SUMMARY - Duration::from_millis(200), "{:?}", ended.elapsed());
    // the window, hidden, is closed for good by the next download
    assert!(p.scanner.lyrics_win.as_ref().is_some_and(|w| w.hidden));
    assert!(p.scanner.lyrics_missing.contains(&quiet) && !p.scanner.lyrics_missing.contains(&sun));

    // ---- × stops a download: the song in flight ends, nothing after it
    *hold.lock().unwrap() = "Still Lake".into();
    p.get_lyrics(vec![lake.clone(), calm.clone()]);
    let texts = settle(&ctx, &mut p);
    click(&ctx, &mut p, at(&texts, "Close").expect("Close").center());
    let x = bottom(&p).2.expect("the ×");
    click(&ctx, &mut p, x.center());
    assert!(p.scanner.lyrics_win.as_ref().is_some_and(|w| w.is_stopping()));
    settle(&ctx, &mut p);
    assert_eq!((p.jobs()[0].text.as_str(), bottom(&p).2), ("Stopping after the current song…", None));
    hold.lock().unwrap().clear();
    run_until(&ctx, &mut p, "the stop", |p| p.scanner.lyrics_win.as_ref().is_some_and(|w| !w.running));
    assert!(p.scanner.lyrics_win.as_ref().unwrap().outcomes.iter().all(|o| o.path != calm), "nothing after the song in flight");

    // ---- Japanese
    i18n::set_thread_language("ja");
    assert_eq!(tr!("Getting lyrics: {done} of {total}", done = "1", total = "4"), "歌詞を取得中：4曲中1曲");
    assert_eq!(tr!("+{n} more", n = 2), "ほか2件");
    assert_eq!(tr!("No lyrics found"), "歌詞が見つかりませんでした");
    assert_eq!(tr!("Running in the background"), "バックグラウンドで実行中");
    i18n::set_thread_language("English");

    p.on_exit();
    drop(p);
    std::env::remove_var("REALHIRES_NO_ANIMATION");
    let _ = std::fs::remove_dir_all(&tmp);
}
