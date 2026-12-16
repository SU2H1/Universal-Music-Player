//! Tests of the phone app's 1.2 (issue #96, the user's reports of 2026-12-14): the queue as a
//! page of its own that a finger edits (swipe to remove, hold the handle to move, a tick at each
//! new place), a swipe from the left edge as Back, Updates and Who's Listening? as pages over
//! the whole screen, the keyboard only for a text box, and how long a frame takes while a finger
//! scrolls (`profile_phone_scrolling`, ignored: run it with `--ignored --nocapture`).

use egui::{pos2, vec2, Event, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{musiclib, playerstate};
use std::time::Instant;

use crate::player::{LibView, Page, Player};

const W: f32 = 412.0;
const H: f32 = 915.0;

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
    std::env::set_var(realhires::recap::RECAPS_ENV, tmp.join("recaps.json"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
}

/// One frame at a phone's size, tessellated as the phone would; returns its milliseconds.
fn frame(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> f64 {
    let t = Instant::now();
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        p.logic(ui.ctx());
        p.ui(ui)
    });
    let shapes = std::mem::take(&mut out.shapes);
    let ppp = out.pixels_per_point;
    out.drop_without_applying_deltas();
    let _ = ctx.tessellate(shapes, ppp);
    t.elapsed().as_secs_f64() * 1000.0
}

fn touch(id: u64, phase: egui::TouchPhase, pos: Pos2) -> Event {
    Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos, force: None }
}

/// A finger dragging the page up and down by `dy` points a frame: the frames' times.
fn drag_times(ctx: &egui::Context, p: &mut Player, frames: usize, dy: f32) -> Vec<f64> {
    let mut at = pos2(W / 2.0, H * 0.6);
    let down = Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
    frame(ctx, p, vec![touch(7, egui::TouchPhase::Start, at), Event::PointerMoved(at), down]);
    let mut ms = vec![];
    for i in 0..frames {
        let d = if (i / 15) % 2 == 0 { -dy } else { dy };
        at.y += d;
        ms.push(frame(ctx, p, vec![touch(7, egui::TouchPhase::Move, at), Event::PointerMoved(at)]));
    }
    let up = Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() };
    frame(ctx, p, vec![touch(7, egui::TouchPhase::End, at), up, Event::PointerGone]);
    ms
}

#[test]
#[ignore]
fn profile_phone_scrolling() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-phone12-profile-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    ctx.set_pixels_per_point(2.625);
    let mut p = Player::new(&ctx, Settings::default(), vec![]);
    p.lib = LibView::new(crate::player::tests::invented_tracks());
    frame(&ctx, &mut p, vec![crate::phone::touch_screen_event()]);
    let pages = [
        ("Home", Page::Home),
        ("Library", Page::Library),
        ("All Songs", Page::AllSongs),
        ("Albums", Page::Albums),
        ("Artists", Page::Artists),
        ("Genres", Page::Genres),
        ("Settings", Page::Settings),
        ("Quality", Page::Quality),
    ];
    for (name, page) in pages {
        p.go(page);
        for _ in 0..5 {
            frame(&ctx, &mut p, vec![]);
        }
        let ms = drag_times(&ctx, &mut p, 60, 12.0);
        let mean = ms.iter().sum::<f64>() / ms.len() as f64;
        let max = ms.iter().cloned().fold(0.0, f64::max);
        println!("{name:>10}: frame while a finger scrolls: mean {mean:6.2} ms, max {max:6.2} ms");
    }
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}


fn song(dir: &std::path::Path, n: usize, album: &str, title: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{n:02}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=30", 300 + 20 * n);
    let meta = [format!("title={title}"), "artist=Band".to_string(), format!("album={album}"), format!("track={}", n + 1)];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// A library of `n` songs ("Song 00"…) in two albums, read, at a phone's size; the songs in order.
fn phone_with_songs(tmp: &std::path::Path, n: usize) -> (egui::Context, Player, Vec<String>) {
    isolate(tmp);
    let music = tmp.join("music");
    for i in 0..n {
        song(&music.join(format!("a{}", i / 4)), i, &format!("Album {}", i / 4), &format!("Song {i:02}"));
    }
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == n && !p.library_updating()) {
        assert!(t0.elapsed().as_secs() < 120, "timed out reading the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    run(&ctx, &mut p, vec![crate::phone::touch_screen_event()]);
    let songs: Vec<String> = (0..n).map(|i| p.lib.tracks.iter().find(|t| t.title == format!("Song {i:02}")).unwrap().path.clone()).collect();
    (ctx, p, songs)
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    out.drop_without_applying_deltas();
}

fn settle(ctx: &egui::Context, p: &mut Player) {
    for _ in 0..5 {
        run(ctx, p, vec![]);
    }
}

fn press(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    let down = Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
    run(ctx, p, vec![touch(1, egui::TouchPhase::Start, at), Event::PointerMoved(at), down]);
}

/// The finger moves from `from` to `to` in `steps` frames (a frame is 1/60 s of egui's time).
fn move_to(ctx: &egui::Context, p: &mut Player, from: Pos2, to: Pos2, steps: usize) {
    for i in 1..=steps {
        let at = from + (to - from) * (i as f32 / steps as f32);
        run(ctx, p, vec![touch(1, egui::TouchPhase::Move, at), Event::PointerMoved(at)]);
    }
}

fn lift(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    let up = Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() };
    run(ctx, p, vec![touch(1, egui::TouchPhase::End, at), up, Event::PointerGone]);
    settle(ctx, p);
}

fn swipe(ctx: &egui::Context, p: &mut Player, from: Pos2, to: Pos2, steps: usize) {
    press(ctx, p, from);
    move_to(ctx, p, from, to, steps);
    lift(ctx, p, to);
}

fn upcoming(p: &Player) -> Vec<String> {
    p.queue.as_ref().map(|q| q.up_next(100)).unwrap_or_default()
}

fn queue_row(p: &Player, i: usize) -> (Rect, Rect) {
    p.phone.queue.rows.iter().find(|(k, ..)| *k == i).map(|(_, r, h)| (*r, *h)).unwrap_or_else(|| panic!("no row {i}"))
}

/// The user's asks of 2026-12-14 (issue #96): the Queue button brings Up Next up as a page over
/// the player; a swipe from right to left takes a song out (a short one does not), holding a row
/// or dragging its handle moves it with a tick at each new place and a confirmation at the drop,
/// a tap plays the song, a finger going up or down changes nothing, and ⌄, a swipe to the right
/// and the back gesture take the page down.
#[test]
fn the_queue_page_12() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone12-queue-{}", std::process::id()));
    let (ctx, mut p, songs) = phone_with_songs(&tmp, 8);
    p.play_list(songs.clone(), None, "Songs");
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let fsb = |p: &Player, k: &str| p.full_screen.as_ref().unwrap().hits.button(k).unwrap_or_else(|| panic!("no {k}")).center();
    let at = fsb(&p, "up_next");
    swipe(&ctx, &mut p, at, at, 1);
    let page = p.phone.queue.hit("page").expect("the queue's page");
    assert!(p.full_screen.as_ref().is_some_and(|f| f.up_next && f.hits.up_next_panel == Some(page)), "the Queue button opens the page");
    assert_eq!(page, Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H)), "over the whole screen");
    assert_eq!(p.phone.queue.rows.len(), 7, "the seven songs to come");
    let _ = crate::phone::haptics_asked(&ctx);

    // a short swipe to the left goes back; a long one takes the song out, with a tick and a confirmation
    let (r0, _) = queue_row(&p, 0);
    swipe(&ctx, &mut p, r0.center(), r0.center() - vec2(60.0, 0.0), 10);
    assert_eq!(upcoming(&p), songs[1..].to_vec(), "a short swipe takes nothing out");
    swipe(&ctx, &mut p, r0.center(), r0.center() - vec2(W * 0.6, 0.0), 12);
    assert_eq!(upcoming(&p), songs[2..].to_vec(), "a swipe from right to left takes the song out");
    let asked = crate::phone::haptics_asked(&ctx);
    assert!(asked.contains(&crate::phone::Haptic::Tick) && asked.last() == Some(&crate::phone::Haptic::Confirm), "{asked:?}");

    // up and down scroll: nothing is taken out or moved
    let (r2, _) = queue_row(&p, 2);
    swipe(&ctx, &mut p, r2.center(), r2.center() - vec2(0.0, 150.0), 10);
    assert_eq!(upcoming(&p), songs[2..].to_vec(), "a finger going up only scrolls");
    swipe(&ctx, &mut p, r2.center() - vec2(0.0, 150.0), r2.center() + vec2(0.0, 150.0), 10);

    // the handle moves a song: song 2 two places down, a tick at each new place
    let (r0, h0) = queue_row(&p, 0);
    press(&ctx, &mut p, h0.center());
    move_to(&ctx, &mut p, h0.center(), h0.center() + vec2(0.0, 2.0 * crate::phonequeue::ROW_H + 4.0), 12);
    assert!(p.phone.queue.rows.iter().any(|(i, r, _)| *i == 0 && r.top() > r0.top() + 100.0), "the lifted row follows the finger");
    lift(&ctx, &mut p, h0.center() + vec2(0.0, 2.0 * crate::phonequeue::ROW_H + 4.0));
    let want: Vec<String> = [3, 4, 2, 5, 6, 7].iter().map(|i| songs[*i].clone()).collect();
    assert_eq!(upcoming(&p), want, "the song is dropped two places down");
    let asked = crate::phone::haptics_asked(&ctx);
    let ticks = asked.iter().filter(|h| **h == crate::phone::Haptic::Tick).count();
    assert!(asked.first() == Some(&crate::phone::Haptic::Hold) && ticks == 2 && asked.last() == Some(&crate::phone::Haptic::Confirm), "{asked:?}");

    // holding a row lifts it too: song 2 one place back up
    let (r1, _) = queue_row(&p, 2);
    let at = r1.left_center() + vec2(60.0, 0.0);
    press(&ctx, &mut p, at);
    for _ in 0..30 {
        run(&ctx, &mut p, vec![]);
    }
    move_to(&ctx, &mut p, at, at - vec2(0.0, crate::phonequeue::ROW_H + 4.0), 10);
    lift(&ctx, &mut p, at - vec2(0.0, crate::phonequeue::ROW_H + 4.0));
    let want: Vec<String> = [3, 2, 4, 5, 6, 7].iter().map(|i| songs[*i].clone()).collect();
    assert_eq!(upcoming(&p), want, "a held row is moved");
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(songs[0].clone()), "holding plays nothing");

    // a tap plays the song
    let (r, _) = queue_row(&p, 1);
    swipe(&ctx, &mut p, r.center(), r.center(), 1);
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(songs[2].clone()), "a tap plays the song");

    // ⌄, a swipe to the right and the back gesture take the page down; the player stays
    let close = p.phone.queue.hit("close").unwrap().center();
    swipe(&ctx, &mut p, close, close, 1);
    assert!(p.full_screen.as_ref().is_some_and(|f| !f.up_next), "⌄ closes the page");
    let at = fsb(&p, "up_next");
    swipe(&ctx, &mut p, at, at, 1);
    let (r, _) = queue_row(&p, 0);
    swipe(&ctx, &mut p, r.center() - vec2(100.0, 0.0), r.center() + vec2(150.0, 0.0), 10);
    assert!(p.full_screen.as_ref().is_some_and(|f| !f.up_next), "a swipe to the right closes the page");
    let at = fsb(&p, "up_next");
    swipe(&ctx, &mut p, at, at, 1);
    for pressed in [true, false] {
        run(&ctx, &mut p, vec![Event::Key { key: egui::Key::BrowserBack, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    }
    settle(&ctx, &mut p);
    assert!(p.full_screen.as_ref().is_some_and(|f| !f.up_next), "the back gesture closes the page, not the player");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The user's reports of 2026-12-14 (issue #96): a page moves with a finger going sideways; on a
/// page opened from a tab a swipe from left to right is Back (a short one is not, and one to the
/// left does nothing); the full-screen player follows a finger pulling it down and is left once
/// it is pulled far enough.
#[test]
fn swipes_move_with_the_finger_12() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone12-swipes-{}", std::process::id()));
    let (ctx, mut p, songs) = phone_with_songs(&tmp, 4);
    settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Home);
    p.go(Page::Albums);
    settle(&ctx, &mut p);
    let from = pos2(60.0, 420.0);
    press(&ctx, &mut p, from);
    move_to(&ctx, &mut p, from, from + vec2(80.0, 0.0), 12);
    assert!(p.phone.drag.dx > 50.0, "the page follows the finger: {}", p.phone.drag.dx);
    lift(&ctx, &mut p, from + vec2(80.0, 0.0));
    assert_eq!(p.page, Page::Albums, "a short swipe goes back into place");
    assert_eq!(p.phone.drag.dx, 0.0);
    swipe(&ctx, &mut p, pos2(W - 60.0, 420.0), pos2(60.0, 420.0), 10);
    assert_eq!(p.page, Page::Albums, "nothing to the left of a page opened from a tab");
    swipe(&ctx, &mut p, from, from + vec2(220.0, 0.0), 10);
    assert_eq!(p.page, Page::Home, "a swipe from left to right goes Back");

    // the full-screen player pulled down
    p.play_list(songs.clone(), None, "Songs");
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let cover = p.full_screen.as_ref().and_then(|f| f.hits.cover).expect("the cover").center();
    press(&ctx, &mut p, cover);
    move_to(&ctx, &mut p, cover, cover + vec2(0.0, 100.0), 14);
    assert!(p.pulled() > 60.0, "the player follows the finger down: {}", p.pulled());
    lift(&ctx, &mut p, cover + vec2(0.0, 100.0));
    assert!(p.full_screen.is_some() && p.pulled() == 0.0, "a short pull goes back up");
    swipe(&ctx, &mut p, cover, cover + vec2(0.0, 300.0), 14);
    assert!(p.full_screen.is_none(), "a long pull leaves the player");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// One frame `secs` after the last one (a phone's frames come further apart while it is busy).
fn run_after(ctx: &egui::Context, p: &mut Player, secs: f64, events: Vec<Event>) {
    let time = ctx.input(|i| i.time) + secs;
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, time: Some(time), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    out.drop_without_applying_deltas();
}

/// A finger pulling from `from` to `to` in `steps` frames `secs` apart, held still `hold`
/// seconds before it lifts.
fn pull(ctx: &egui::Context, p: &mut Player, from: Pos2, to: Pos2, steps: usize, secs: f64, hold: f64) {
    let down = Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
    run_after(ctx, p, secs, vec![touch(2, egui::TouchPhase::Start, from), Event::PointerMoved(from), down]);
    for i in 1..=steps {
        let at = from + (to - from) * (i as f32 / steps as f32);
        run_after(ctx, p, secs, vec![touch(2, egui::TouchPhase::Move, at), Event::PointerMoved(at)]);
    }
    let mut waited = 0.0;
    while waited < hold {
        run_after(ctx, p, 0.05, vec![]);
        waited += 0.05;
    }
    let up = Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() };
    run_after(ctx, p, secs, vec![touch(2, egui::TouchPhase::End, to), up, Event::PointerGone]);
    settle(ctx, p);
}

/// Android 1.4.0 (the user's report of 2026-12-16, "When I try to pull down when full screen,
/// its not as responsive"): a finger pulls the full-screen player down from anywhere on it but
/// the seek bar, also on a slant, and a quick short pull leaves it, also when the phone's frames
/// come too far apart for egui to know the finger's speed; a slow short pull, or one held still
/// before the finger lifts, puts it back.
#[test]
fn pulling_the_player_down_140() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone12-pull-{}", std::process::id()));
    let (ctx, mut p, songs) = phone_with_songs(&tmp, 4);
    p.play_list(songs.clone(), None, "Songs");
    let open = |ctx: &egui::Context, p: &mut Player| {
        if p.full_screen.is_none() {
            p.toggle_full_screen();
        }
        settle(ctx, p);
        p.full_screen.as_ref().map(|f| f.hits.clone()).expect("the full-screen player")
    };
    let hits = open(&ctx, &mut p);
    let cover = hits.cover.expect("the cover");
    let title = hits.title.expect("the title");
    let seek = hits.seek.expect("the seek bar");

    // the song's name, below the picture, takes the finger too; a slow short pull goes back up
    let from = title.center();
    press(&ctx, &mut p, from);
    move_to(&ctx, &mut p, from, from + vec2(0.0, 100.0), 40);
    assert!(p.pulled() > 60.0, "the player follows the finger from the song's name: {}", p.pulled());
    lift(&ctx, &mut p, from + vec2(0.0, 100.0));
    assert!(p.full_screen.is_some() && p.pulled() == 0.0, "a slow short pull goes back up");

    // a pull on a slant from the top of the screen, beside the picture's square
    let from = pos2(W - 30.0, cover.top() - 20.0);
    pull(&ctx, &mut p, from, from + vec2(-130.0, 230.0), 20, 1.0 / 60.0, 0.0);
    assert!(p.full_screen.is_none(), "a long pull on a slant leaves the player");

    // a quick short pull, its frames 60 ms apart (egui then knows no speed when the finger lifts)
    open(&ctx, &mut p);
    let from = cover.center();
    pull(&ctx, &mut p, from, from + vec2(0.0, 120.0), 4, 0.06, 0.0);
    assert!(p.full_screen.is_none(), "a quick short pull leaves the player");

    // the same pull held still before the finger lifts goes back up
    open(&ctx, &mut p);
    pull(&ctx, &mut p, from, from + vec2(0.0, 120.0), 4, 0.06, 0.3);
    assert!(p.full_screen.is_some() && p.pulled() == 0.0, "a pull held still goes back up");

    // the seek bar keeps its finger
    let from = seek.center();
    press(&ctx, &mut p, from);
    move_to(&ctx, &mut p, from, from + vec2(0.0, 120.0), 12);
    assert_eq!(p.pulled(), 0.0, "the seek bar's finger does not pull the player");
    lift(&ctx, &mut p, from + vec2(0.0, 120.0));
    assert!(p.full_screen.is_some());
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Android 1.4.0 (the user's reports of 2026-12-16, "So is jacket down to up swipe for lyrics"
/// [as unresponsive as the pull down] and "Weird square outline artifact for lyrics"): a finger
/// going up anywhere on the picture opens the lyrics while it is still down, and the lyrics have
/// no fades in the page's colour at their top and bottom.
#[test]
fn swiping_up_for_the_lyrics_140() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone12-lyrics-{}", std::process::id()));
    let (ctx, mut p, songs) = phone_with_songs(&tmp, 4);
    let lines: String = (0..40).map(|i| format!("[00:{:02}.00]Line number {i}\n", i)).collect();
    std::fs::write(std::path::Path::new(&songs[0]).with_extension("lrc"), lines).unwrap();
    p.play_list(songs.clone(), None, "Songs");
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let cover = p.full_screen.as_ref().and_then(|f| f.hits.cover).expect("the cover");
    // beside the square of the cover, a little to the side: the lyrics open before the finger lifts
    let from = pos2(W - 16.0, cover.center().y);
    press(&ctx, &mut p, from);
    move_to(&ctx, &mut p, from, from + vec2(-12.0, -50.0), 5);
    assert!(p.full_screen.as_ref().is_some_and(|f| f.lyrics), "a finger going up opens the lyrics while it is down");
    lift(&ctx, &mut p, from + vec2(-12.0, -50.0));
    assert!(p.full_screen.as_ref().is_some_and(|f| f.lyrics && f.hits.lyrics.is_some()), "the lyrics stay");
    // no strip in the page's colour at the lyrics' top or bottom (egui's fades: a gradient mesh
    // as wide as the lines and `scroll.fade.size` high)
    let fade = egui::style::ScrollFadeStyle::default().size;
    let lyrics = p.np_hits.lyrics_rect.expect("the lyrics");
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let strips: Vec<Rect> = out
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Mesh(m) => Some(m.calc_bounds()),
            _ => None,
        })
        .filter(|r| (r.height() - fade).abs() < 0.5 && r.width() > lyrics.width() * 0.8 && lyrics.expand(2.0).contains_rect(*r))
        .collect();
    out.drop_without_applying_deltas();
    assert!(strips.is_empty(), "fades over the lyrics: {strips:?}");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

fn tap(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    press(ctx, p, at);
    lift(ctx, p, at);
}

fn search_focused(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.has_focus(egui::Id::new("player-search")))
}

fn recent_at(p: &Player, key: &str) -> Pos2 {
    p.phone.recent.iter().find(|(k, _)| k == key).map(|(_, r)| r.center()).unwrap_or_else(|| panic!("no {key}: {:?}", p.phone.recent))
}

/// The user's asks of 2026-12-14: the Search tab with nothing typed shows a card for every page,
/// Songs and Audiobooks first ("We currently have a lot of free spaces in search bar when idle"),
/// and a tap on the box shows the recent searches ("When you click on search bar, should display
/// past search results, should be able to remove them"): the words searched for (a tap searches
/// again, the arrow puts them back in the box) and what was opened from the results (a tap opens
/// it again); Clear all takes them all away.
#[test]
fn the_search_tab_12() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone12-search-{}", std::process::id()));
    let (ctx, mut p, songs) = phone_with_songs(&tmp, 6);
    settle(&ctx, &mut p);

    // ---- the cards: Songs and Audiobooks, then the side drawer's pages, two side by side
    let at = p.phone.hit("search").unwrap().center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Search);
    assert!(!search_focused(&ctx), "the cards first, without the keyboard");
    let names: Vec<&str> = p.phone.browse.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names[..2], ["Songs", "Audiobooks"], "{names:?}");
    for page in ["Moods", "Genres", "Albums", "Artists", "Album Artists", "Playlists", "Liked Songs", "Recently Played", "Your Stats"] {
        assert!(names.contains(&page), "no {page} card: {names:?}");
    }
    assert!(!names.contains(&"All Songs"), "Songs once: {names:?}");
    let card = |p: &Player, n: &str| p.phone.browse.iter().find(|(k, _)| k == n).unwrap().1;
    let (a, b) = (card(&p, "Songs"), card(&p, "Audiobooks"));
    assert!(a.top() == b.top() && a.right() < b.left() && a.left() >= 0.0 && b.right() <= W, "{a:?} {b:?}");
    let at = card(&p, "Genres").center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Genres);
    let at = p.phone.hit("search").unwrap().center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Search);

    // ---- the box takes the keyboard; with nothing searched yet the cards stay
    let at = p.phone.hit("search_box").unwrap().center();
    tap(&ctx, &mut p, at);
    assert!(search_focused(&ctx), "the box takes the keyboard");
    assert!(p.phone.recent.is_empty() && !p.phone.browse.is_empty());
    // words, then a song played from the results
    run(&ctx, &mut p, vec![Event::Text("Song 05".into())]);
    std::thread::sleep(std::time::Duration::from_millis(250));
    settle(&ctx, &mut p);
    assert_eq!(p.search_query, "Song 05");
    let row = p.phone.rows.iter().find(|(path, ..)| *path == songs[5]).unwrap_or_else(|| panic!("no row: {:?}", p.phone.rows)).1;
    tap(&ctx, &mut p, pos2(row.left() + 80.0, row.center().y));
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(songs[5].clone()));
    settle(&ctx, &mut p);
    assert_eq!(p.state.recent_searches, ["Song 05"]);
    assert_eq!(p.state.recent_found, [format!("song:{}", songs[5])]);

    // ---- emptied: the cards again; a tap on the box: the recent searches
    p.search.clear();
    p.search_due = Some(Instant::now());
    settle(&ctx, &mut p);
    assert!(!p.phone.browse.is_empty() && p.phone.recent.is_empty(), "{:?}", p.phone.recent);
    let at = p.phone.hit("search_box").unwrap().center();
    tap(&ctx, &mut p, at);
    assert!(search_focused(&ctx) && p.phone.browse.is_empty(), "{:?}", p.phone.browse);
    let jacket = recent_at(&p, &format!("song:{}", songs[5]));
    let words = recent_at(&p, "words:Song 05");
    assert!(jacket.y < words.y, "the jackets above the words");
    // the arrow puts the words back into the box, which keeps the keyboard
    let at = recent_at(&p, "fill:Song 05");
    tap(&ctx, &mut p, at);
    assert_eq!(p.search, "Song 05");
    assert!(search_focused(&ctx));
    p.search.clear();
    p.search_due = Some(Instant::now());
    settle(&ctx, &mut p);
    // a tap on the words searches for them again
    let at = recent_at(&p, "words:Song 05");
    tap(&ctx, &mut p, at);
    assert_eq!(p.search, "Song 05");
    std::thread::sleep(std::time::Duration::from_millis(50));
    settle(&ctx, &mut p);
    assert_eq!(p.search_query, "Song 05");
    // a tap on the jacket plays the song again
    p.search.clear();
    p.search_due = Some(Instant::now());
    settle(&ctx, &mut p);
    let at = p.phone.hit("search_box").unwrap().center();
    tap(&ctx, &mut p, at);
    p.play_list(vec![songs[0].clone()], Some(&songs[0]), "Test");
    settle(&ctx, &mut p);
    let at = recent_at(&p, &format!("song:{}", songs[5]));
    tap(&ctx, &mut p, at);
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(songs[5].clone()));
    // Clear all
    let at = p.phone.hit("search_box").unwrap().center();
    tap(&ctx, &mut p, at);
    let at = recent_at(&p, "clear");
    tap(&ctx, &mut p, at);
    assert!(p.state.recent_searches.is_empty() && p.state.recent_found.is_empty());
    settle(&ctx, &mut p);
    assert!(p.phone.recent.is_empty() && !p.phone.browse.is_empty(), "the cards when nothing is left");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The user's ask of 2026-12-14: "Song map should be pinchable to zoom in or out". Two fingers
/// moving apart zoom in around the place between them, which stays under them; moving together
/// zoom out.
#[test]
fn pinch_zooms_the_song_map_12() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone12-pinch-{}", std::process::id()));
    let (ctx, mut p, _) = phone_with_songs(&tmp, 2);
    p.go(Page::SongMap);
    settle(&ctx, &mut p);
    // (a busy part of the map in the middle: jazz, as the search puts it there)
    p.song_map.found = Some("jazz".into());
    p.song_map.scroll_to = true;
    settle(&ctx, &mut p);
    p.song_map.found = None;
    settle(&ctx, &mut p);
    assert!((p.song_map.scale - 1.0).abs() < 1e-6);
    let c = p.song_map.rect.center();
    // the name nearest the middle, and where it is
    let near = |p: &Player| p.song_map.drawn.iter().min_by(|a, b| (a.1.min - c).length().total_cmp(&(b.1.min - c).length())).map(|d| (d.0.clone(), d.1.min)).unwrap();
    let (name, before) = near(&p);
    let pinch = |p: &mut Player, from: f32, to: f32| {
        let at = |d: f32| (c - vec2(d, 0.0), c + vec2(d, 0.0));
        let (a, b) = at(from);
        let down = Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        run(&ctx, p, vec![touch(1, egui::TouchPhase::Start, a), touch(2, egui::TouchPhase::Start, b), Event::PointerMoved(a), down]);
        for i in 1..=10 {
            let (a, b) = at(from + (to - from) * i as f32 / 10.0);
            run(&ctx, p, vec![touch(1, egui::TouchPhase::Move, a), touch(2, egui::TouchPhase::Move, b), Event::PointerMoved(a)]);
        }
        let (a, b) = at(to);
        let up = Event::PointerButton { pos: a, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() };
        run(&ctx, p, vec![touch(1, egui::TouchPhase::End, a), touch(2, egui::TouchPhase::End, b), up, Event::PointerGone]);
        settle(&ctx, p);
    };
    pinch(&mut p, 40.0, 70.0);
    // (egui measures a pinch from the frame after both fingers came down: about 70/43 here)
    assert!(p.song_map.scale > 1.5 && p.song_map.scale < 1.76, "zoomed in: {}", p.song_map.scale);
    let after = p.song_map.drawn.iter().find(|d| d.0 == name).map(|d| d.1.min).expect("the name is still in view");
    let want = c + (before - c) * p.song_map.scale;
    assert!((after - want).length() < 6.0, "the place between the fingers stays under them: {before:?} → {after:?}, wanted {want:?}");
    let zoomed = p.song_map.scale;
    pinch(&mut p, 70.0, 35.0);
    assert!(p.song_map.scale < zoomed * 0.6 && p.song_map.scale > 0.5, "zoomed out: {zoomed} → {}", p.song_map.scale);
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
