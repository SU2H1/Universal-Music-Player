//! Android 1.13: the phone leaves the computer's library by itself (the tests, Rust app only), in
//! the user's words of 2026-12-26: "After 5 minutes of not playing a song disconnect
//! automatically"; headlessly in the window of a phone, with a computer on 127.0.0.1 and a
//! second in place of the five minutes.
//!
//! * A song that plays keeps the connection however long it plays, and so does a touch; a paused
//!   one is left after a while: the phone's own library is back, the line above the pages says why
//!   and has Connect, and nothing connects while the app stays open.
//! * The app opened again connects by itself, with the paused song, its place, its Up Next and the
//!   full-screen player; so does the next start of the app, with the song's album.
//! * With Never in the settings nothing of it happens (the other choices: `connauto114.rs`).
//! * Play on the widget brings the song back and plays it; Disconnect forgets it.

use egui::{pos2, vec2, Rect};
use realhires::musiclib::Track;
use realhires::playerstate;
use realhires::{i18n, netshare};
use std::time::{Duration, Instant};

use crate::connmoods258::{office, Office};
use crate::phonelibrary::Stand;
use crate::phonelibrary253::{isolate, pair, phone, run, run_until, serve, settle, shows, song, tap, tap_hit, W};
use crate::player::{Page, Player};

const SOON: Duration = Duration::from_millis(1000);

/// Runs the app for `time`.
pub(crate) fn wait(ctx: &egui::Context, p: &mut Player, time: Duration) {
    let t0 = Instant::now();
    while t0.elapsed() < time {
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The app in the background: only `Player::logic()` runs, as `android.rs` calls it.
pub(crate) fn hidden(ctx: &egui::Context, p: &mut Player) {
    let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, 915.0))), ..Default::default() };
    raw.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { minimized: Some(true), ..Default::default() });
    let _ = ctx.run_logic(&raw, |ctx| p.logic(ctx));
    std::thread::sleep(Duration::from_millis(10));
}

fn title(p: &Player) -> String {
    p.now.as_ref().and_then(|n| p.lib.track(&n.path)).map(|t| t.title.clone()).unwrap_or_default()
}

fn up_next(p: &Player) -> Vec<String> {
    let q = p.queue.as_ref().unwrap();
    q.order[q.pos..].iter().map(|o| p.lib.track(o).unwrap().title.clone()).collect()
}

#[test]
fn a_phone_leaves_a_computers_library_when_no_song_plays_113() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connidle113-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 30)).collect();
    let Office { hub, media: _media, .. } = office(&tmp, &songs);
    let server = serve(&hub, 0, &tmp);
    let link = pair(&hub, &server);
    let location = link.location.clone();
    let ctx = egui::Context::default();
    let (mut p, own) = phone(&ctx, &tmp);
    p.state.remote_links = vec![link];
    assert!(!p.connlib.rest.on, "only on Android");
    (p.connlib.rest.on, p.connlib.rest.soon) = (true, Some(SOON));
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the computer's library", |p| p.connlib.is_connected());
    let path = |p: &Player, title: &str| p.lib.tracks.iter().find(|t| t.title == title).unwrap().path.clone();

    // ---- while a song plays it stays, and while somebody uses the app
    p.go(Page::Home);
    let list = ["Three", "One", "Two"].map(|t| path(&p, t)).to_vec();
    p.play_list(list.clone(), Some(&list[1]), "My List");
    run_until(&ctx, &mut p, "the song", |p| p.is_playing() && p.engine.position().is_some_and(|s| s > 0.0));
    p.seek(12.0);
    wait(&ctx, &mut p, SOON * 2);
    assert!(p.connlib.is_connected() && p.is_playing());
    p.toggle_play();
    let paused = p.engine.position().unwrap();
    assert!(paused >= 12.0, "{paused}");
    let t0 = Instant::now();
    while t0.elapsed() < SOON * 2 {
        tap(&ctx, &mut p, pos2(W / 2.0, 2.0));
    }
    assert!(p.connlib.is_connected(), "not under the user's finger");

    // ---- nor with Never in Settings → Network → Disconnect when no song plays
    p.scanner.cfg.disconnect_after = "Never".into();
    wait(&ctx, &mut p, SOON * 2);
    assert!(p.connlib.is_connected());
    p.scanner.cfg.disconnect_after = realhires::settings::Settings::default().disconnect_after;

    // ---- then it is left by itself: the phone's library, on the page that was open
    run_until(&ctx, &mut p, "the phone's library", |p| !p.connlib.is_connected() && p.lib.tracks.len() == 1);
    assert!(p.lib.tracks[0].path == own.path && p.now.is_none() && p.page == Page::Home);
    assert!(p.state.connected_library == location && p.library_stand(&location) == Stand::Resting);
    let kept = playerstate::load(None);
    assert_eq!(kept.connected_library, location, "it is connected again at the next start");
    let (code, at) = kept.remote_links[0].paused.clone().expect("the paused song");
    assert!(code == netshare::song_hash(&songs[0].path) && (at - paused).abs() < 0.5, "{code} {at}");
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Disconnected from Office PC") && shows(&t, "No song played for 5 minutes.") && shows(&t, "Connect"), "{t:?}");
    wait(&ctx, &mut p, SOON);
    assert!(p.connlib.connecting().is_none() && !p.connlib.is_connected(), "not while the app stays open");
    p.go(Page::Network(String::new()));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Disconnected. No song played for 5 minutes.") && t.iter().all(|(_, r)| r.right() <= W), "{t:?}");
    // (All Songs is one of the pages whose line is only there when something is amiss)
    p.go(Page::AllSongs);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Disconnected from Office PC") && p.phone.hit("connected_button").is_some(), "{t:?}");
    p.play_list(vec![own.path.clone()], Some(&own.path), "");
    let t = settle(&ctx, &mut p);
    assert!(!shows(&t, "Disconnected from Office PC"), "the phone's own library is in use: {t:?}");
    p.leave_playing();
    p.go(Page::Home);
    settle(&ctx, &mut p);

    // ---- Connect: the library, and the song where it was, with what comes after it
    tap_hit(&ctx, &mut p, "connected_button");
    run_until(&ctx, &mut p, "the library again", |p| p.connlib.is_connected());
    let back = |p: &mut Player| {
        assert_eq!((title(p), p.is_playing(), up_next(p)), ("One".into(), false, vec!["One".to_string(), "Two".into()]));
        assert!(p.state.remote_links[0].paused.is_none());
        run_until(&ctx, p, "the song's place", |p| p.engine.position().is_some_and(|s| (s - paused).abs() < 0.5));
    };
    back(&mut p);
    assert_eq!(p.queue_name, "My List");

    // ---- in the background, with the full-screen player open; opening the app brings it all back
    p.go(Page::Home);
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let t0 = Instant::now();
    while p.connlib.is_connected() {
        assert!(t0.elapsed() < Duration::from_secs(60));
        hidden(&ctx, &mut p);
    }
    assert!(p.now.is_none() && p.full_screen.is_none());
    for _ in 0..30 {
        hidden(&ctx, &mut p);
    }
    assert!(p.connlib.connecting().is_none(), "not while it is in the background");
    run_until(&ctx, &mut p, "the library, by itself", |p| p.connlib.is_connected());
    back(&mut p);
    assert!(p.queue_name == "My List" && p.full_screen.is_some() && p.page == Page::Home);
    p.toggle_full_screen();

    // ---- Play on the phone's widget
    run_until(&ctx, &mut p, "the phone's library", |p| !p.connlib.is_connected());
    p.toggle_play();
    run_until(&ctx, &mut p, "the song to go on", |p| p.is_playing() && p.engine.position().is_some_and(|s| s >= paused));
    assert_eq!(title(&p), "One");
    p.toggle_play();

    // ---- the app was closed meanwhile: its next start connects, with the song's album
    run_until(&ctx, &mut p, "the phone's library", |p| !p.connlib.is_connected());
    let at = p.state.remote_links[0].paused.clone().unwrap().1;
    drop(p);
    let ctx = egui::Context::default();
    let cfg = realhires::settings::load(None);
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library at the start", |p| p.connlib.is_connected());
    assert_eq!((title(&p), p.is_playing(), up_next(&p)), ("One".into(), false, vec!["One".to_string(), "Two".into(), "Three".into()]));
    run_until(&ctx, &mut p, "the song's place", |p| p.engine.position().is_some_and(|s| (s - at).abs() < 0.5));

    // ---- Disconnect: nothing of it is kept, and opening the app connects no more
    (p.connlib.rest.on, p.connlib.rest.soon) = (true, Some(SOON));
    run_until(&ctx, &mut p, "the phone's library", |p| !p.connlib.is_connected());
    assert_eq!(p.library_stand(&location), Stand::Resting);
    p.disconnect_library();
    assert!(p.state.connected_library.is_empty() && p.state.remote_links[0].paused.is_none());
    p.go(Page::Home);
    let t = settle(&ctx, &mut p);
    assert!(!shows(&t, "Disconnected from") && p.phone.hit("connected_button").is_none(), "{t:?}");
    hidden(&ctx, &mut p);
    wait(&ctx, &mut p, SOON);
    assert!(!p.connlib.is_connected() && p.connlib.connecting().is_none());
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
