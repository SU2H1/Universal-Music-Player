//! 2.30 (issue #13, the user's reports of 2026-12-11; the tests, Rust app only), headlessly
//! in windows like the CI runners' screens:
//!
//! * 1bp: on the score cards of Playback info, each line's points sit on the first line of
//!   their reason, also when the reason wraps.
//! * 1bg: the boxes of the signal path are as tall as the tallest one (a device name that
//!   wraps), and the arrows between them are in their middle.
//! * 1bq: the Search page scrolls as a whole: the title, the artists and the albums go up
//!   with the songs, and the last song can be reached.
//! * 1br: the sidebar's scrolling list ends where its foot (Quality Check, Settings and the
//!   jobs running) begins, also when the foot is taller than it used to be.
//! * item 30: the sleep timer.

use std::process::Command;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, Rect};
use realhires::fidelity::Score;
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};

use crate::infowin::{score_card, signal_path, Card, Stage};
use crate::player::{Page, Player};

/// Every text of a frame: (text, where its galley was laid out, the part of it shown).
type Texts = Vec<(String, Rect, Rect)>;

fn texts_of(out: &egui::FullOutput) -> Texts {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => {
                let r = Rect::from_min_size(t.pos, t.galley.size());
                out.push((t.galley.text().to_string(), r, r.intersect(clip)));
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut v));
    v
}

fn at<'a>(texts: &'a Texts, text: &str) -> &'a (String, Rect, Rect) {
    texts.iter().rev().find(|(t, ..)| t == text).unwrap_or_else(|| panic!("{text:?} among {:?}", texts.iter().map(|t| t.0.as_str()).collect::<Vec<_>>()))
}

/// A frame of a bare window `w` wide with `add` in a panel; its texts and the frame's
/// stroked rectangles (the boxes).
fn bare(ctx: &egui::Context, w: f32, add: &mut dyn FnMut(&mut egui::Ui)) -> (Texts, Vec<Rect>) {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, 600.0))), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| add(ui));
    });
    let texts = texts_of(&out);
    let mut boxes = vec![];
    fn rects(shape: &egui::Shape, out: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Rect(r) if r.stroke.width > 0.0 => out.push(r.rect),
            egui::Shape::Vec(v) => v.iter().for_each(|s| rects(s, out)),
            _ => {}
        }
    }
    out.shapes.iter().for_each(|s| rects(&s.shape, &mut boxes));
    out.drop_without_applying_deltas();
    (texts, boxes)
}

#[test]
fn score_points_sit_on_their_reasons_line_230() {
    i18n::set_thread_language("English");
    let pal = crate::look::palette(true);
    let score = Score {
        points: 93,
        word: "High quality",
        lines: vec![
            "Changed samples are rounded to 16 bits with dither (−2)".into(),
            "The sound is changed by the equalizer, the DSP chain and the VST plugins, which changes how every song sounds: their DSP score is 85 (−5)".into(),
            "The tone changes by up to 3.2 dB, around 31.5 Hz (−13)".into(),
        ],
    };
    let ctx = egui::Context::default();
    let mut texts = vec![];
    for _ in 0..3 {
        texts = bare(&ctx, 420.0, &mut |ui| score_card(ui, &pal, "Fidelity", Card::Score(&score))).0;
    }
    let mut wrapped = false;
    for line in &score.lines {
        let (reason, points) = crate::infowin::split_points(line);
        let (r, p) = (at(&texts, &reason).1, at(&texts, &points).1);
        wrapped |= r.height() > p.height() * 1.5;
        assert!((r.top() - p.top()).abs() < 0.5, "{points} on the first line of {reason:?}: reason at {r:?}, points at {p:?}");
        assert!(p.left() > r.right() - 1.0, "the points at the right of their reason");
    }
    assert!(wrapped, "a reason wraps in a card this narrow");
}

#[test]
fn signal_path_boxes_line_up_230() {
    i18n::set_thread_language("English");
    let pal = crate::look::palette(true);
    let stage = |name: &'static str, detail: &str, changes: bool| Stage { name, detail: detail.into(), changes };
    let stages = vec![
        stage("File", "FLAC · 24-bit · 44.1 kHz", false),
        stage("ReplayGain", "Off", false),
        stage("Equalizer", "On", true),
        stage("DSP chain", "Off", false),
        stage("Volume", "100%", false),
        stage("Resampling", "None", false),
        stage("Device", "スピーカー (2- FiiO Q series) · 44.1 kHz · Exclusive mode", false),
    ];
    let ctx = egui::Context::default();
    let (mut texts, mut boxes) = (vec![], vec![]);
    for _ in 0..4 {
        (texts, boxes) = bare(&ctx, 820.0, &mut |ui| signal_path(ui, &pal, &stages));
    }
    // the device's name wraps
    let device = at(&texts, "スピーカー (2- FiiO Q series) · 44.1 kHz · Exclusive mode").1;
    let one = at(&texts, "Off").1;
    assert!(device.height() > one.height() * 1.5, "the device's name wraps: {device:?}");
    assert_eq!(boxes.len(), stages.len(), "a box per stage: {boxes:?}");
    let row = boxes[0];
    for b in &boxes {
        assert!((b.height() - row.height()).abs() < 0.5, "every box as tall as the tallest: {boxes:?}");
        assert!((b.center().y - row.center().y).abs() < 0.5, "and on one line: {boxes:?}");
    }
    let arrows: Vec<Rect> = texts.iter().filter(|t| t.0 == "→").map(|t| t.1).collect();
    assert_eq!(arrows.len(), stages.len() - 1);
    for a in &arrows {
        assert!((a.center().y - row.center().y).abs() < 2.0, "the arrow {a:?} in the middle of the boxes {row:?}");
    }
    // a box's text sits in its middle
    let file = at(&texts, "FLAC · 24-bit · 44.1 kHz").1;
    let name = at(&texts, "File").1;
    let middle = (name.top() + file.bottom()) / 2.0;
    assert!((middle - row.center().y).abs() < 2.0, "the File box's text in its middle: {name:?}..{file:?} in {row:?}");
}

// ------------------------------------------------------------- with a player ---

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
    std::env::set_var(realhires::librarydata::LOCAL_ENV, tmp.join("library-data.json"));
}

fn run(ctx: &egui::Context, p: &mut Player, size: egui::Vec2, events: Vec<Event>) -> Texts {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let texts = texts_of(&out);
    out.drop_without_applying_deltas();
    texts
}

fn settle(ctx: &egui::Context, p: &mut Player, size: egui::Vec2) -> Texts {
    for _ in 0..4 {
        run(ctx, p, size, vec![]);
    }
    run(ctx, p, size, vec![])
}

/// A player whose library holds `n` short songs "Tone 1"... by "Tone Artist" on two albums.
fn player(ctx: &egui::Context, tmp: &std::path::Path, n: usize) -> Player {
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    for i in 1..=n {
        let out = music.join(format!("{i:02}.flac")).to_string_lossy().into_owned();
        let src = format!("sine=frequency={}:sample_rate=8000:duration=1", 200 + 10 * i);
        let (title, album) = (format!("title=Tone {i}"), format!("album=Tone Album {}", 1 + i % 2));
        let args = ["-v", "error", "-y", "-f", "lavfi", "-i", &src, "-metadata", &title, "-metadata", "artist=Tone Artist", "-metadata", &album, &out];
        assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    }
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == n && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(ctx, &mut p, vec2(W, H), vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    p
}

fn wheel(ctx: &egui::Context, p: &mut Player, at: egui::Pos2, dy: f32) {
    let e = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, dy),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: Default::default(),
    };
    run(ctx, p, vec2(W, H), vec![Event::PointerMoved(at), e]);
}

#[test]
fn search_page_and_sidebar_scroll_cleanly_230() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-fixes230-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let n = 40;
    let mut p = player(&ctx, &tmp, n);

    // ---- 1bq: the Search page scrolls as a whole
    p.search = "tone".into();
    p.search_due = Some(Instant::now());
    let texts = settle(&ctx, &mut p, vec2(W, H));
    assert_eq!(p.page, Page::Search);
    let title = "Results for “tone”";
    let top = at(&texts, title).2;
    assert!(top.is_positive(), "the title is shown");
    assert!(
        texts.iter().any(|x| x.0 == "Albums" && x.2.is_positive() && (x.2.left() - top.left()).abs() < 2.0),
        "the albums are shown: {:?}",
        texts.iter().filter(|t| t.0 == "Albums").collect::<Vec<_>>()
    );
    let page = pos2(top.left() + 300.0, H * 0.5);
    for _ in 0..60 {
        wheel(&ctx, &mut p, page, -400.0);
    }
    let texts = settle(&ctx, &mut p, vec2(W, H));
    let shown = |texts: &Texts, t: &str| texts.iter().any(|x| x.0 == t && x.2.is_positive() && x.2.height() > 4.0);
    assert!(!shown(&texts, title), "the title went up with the songs");
    // the page's "Albums" heading (the sidebar's entry is further left)
    let left = top.left();
    let heading = |texts: &Texts| texts.iter().any(|x| x.0 == "Albums" && x.2.is_positive() && x.2.height() > 4.0 && (x.2.left() - left).abs() < 2.0);
    assert!(!heading(&texts), "so did the albums");
    let last = format!("Tone {n}");
    assert!(shown(&texts, &last), "the last song can be reached: {:?}", texts.iter().filter(|t| t.2.is_positive()).map(|t| t.0.as_str()).collect::<Vec<_>>());
    let last_rect = texts.iter().rev().find(|t| t.0 == last).unwrap().2;
    assert!(last_rect.bottom() <= H, "inside the window");
    // and back to the top
    for _ in 0..60 {
        wheel(&ctx, &mut p, page, 400.0);
    }
    let texts = settle(&ctx, &mut p, vec2(W, H));
    assert!(shown(&texts, title), "the title comes back");
    assert!(heading(&texts), "and the albums");

    // ---- 1br: the sidebar's list stops where its foot begins, with a foot of several lines
    // in a short window (its list then scrolls)
    p.libdata.message = Some((
        "Brought in: 12 liked songs, 3 playlists, 1,200 plays, 4 colour labels and the equalizers of 2 songs, from the computer this library was used on before.".into(),
        false,
    ));
    let size = vec2(W, 560.0);
    let texts = settle(&ctx, &mut p, size);
    let foot_top = ["Quality Check", "Settings"].iter().map(|t| at(&texts, t).2.top()).fold(f32::INFINITY, f32::min);
    let rows: Vec<(String, Rect)> = p.layout_ui.sidebar_rows.iter().filter(|(k, _)| k != "quality" && k != "settings").cloned().collect();
    assert!(rows.len() > 8, "the sidebar's list: {rows:?}");
    for (key, _) in &rows {
        let name = p.entry_label(key);
        for t in texts.iter().filter(|t| t.0 == name && t.2.is_positive() && t.2.left() < 260.0) {
            assert!(t.2.bottom() <= foot_top + 0.5, "{name:?} at {:?} is drawn over the foot (from {foot_top})", t.2);
        }
    }
    // scrolled to its end, the list's last entry is above the foot too
    for _ in 0..30 {
        run(&ctx, &mut p, size, vec![
            Event::PointerMoved(pos2(100.0, 200.0)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -400.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Default::default(),
            },
        ]);
    }
    let texts = settle(&ctx, &mut p, size);
    let foot_top = ["Quality Check", "Settings"].iter().map(|t| at(&texts, t).2.top()).fold(f32::INFINITY, f32::min);
    for (key, _) in &rows {
        let name = p.entry_label(key);
        for t in texts.iter().filter(|t| t.0 == name && t.2.is_positive() && t.2.left() < 260.0) {
            assert!(t.2.bottom() <= foot_top + 0.5, "scrolled: {name:?} at {:?} is drawn over the foot (from {foot_top})", t.2);
        }
    }
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Item 30: the sleep timer's button sits beside Repeat; when its time is up the playback
/// pauses (and can go on where it stopped), and "At the end of this song" stops the playback
/// when the song ends, with nothing following it.
#[test]
fn sleep_timer_pauses_or_stops_at_the_end_of_the_song_230() {
    use crate::player::SleepTimer;
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-sleep230-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let mut p = player(&ctx, &tmp, 3);
    let mut list: Vec<String> = p.lib.tracks.iter().map(|t| t.path.clone()).collect();
    list.sort();
    p.play_list(list.clone(), None, "Songs");
    settle(&ctx, &mut p, vec2(W, H));
    assert!(p.is_playing());
    let b = p.sleep_button;
    assert!(b.is_positive() && b.bottom() <= H && b.left() >= 0.0, "the sleep timer's button is shown: {b:?}");
    assert!(p.sleep_text().is_none());

    // the time is up: paused, not stopped
    p.set_sleep(Some(SleepTimer::At(Instant::now() + Duration::from_secs(30 * 60))));
    assert_eq!(p.sleep_text().as_deref(), Some("Playback pauses in 30 minutes."));
    p.set_sleep(Some(SleepTimer::At(Instant::now())));
    run(&ctx, &mut p, vec2(W, H), vec![]);
    assert!(p.sleep.is_none(), "the timer is done");
    assert!(!p.is_playing() && p.now.as_ref().is_some_and(|n| n.active), "paused where it was");

    // the end of the song: nothing follows it
    p.play_list(list.clone(), None, "Songs");
    run(&ctx, &mut p, vec2(W, H), vec![]);
    p.set_sleep(Some(SleepTimer::EndOfSong));
    assert_eq!(p.sleep_text().as_deref(), Some("Playback stops at the end of this song."));
    let first = p.now.as_ref().unwrap().path.clone();
    let t0 = Instant::now();
    while p.now.as_ref().is_some_and(|n| n.active) {
        assert!(t0.elapsed() < Duration::from_secs(20), "the song did not end");
        run(&ctx, &mut p, vec2(W, H), vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(p.now.as_ref().unwrap().path, first, "no song followed");
    assert!(p.sleep.is_none());
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
