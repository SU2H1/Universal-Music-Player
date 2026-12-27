//! Android 1.14: when a phone connects to the computer's library by itself, and leaves it (the
//! tests, Rust app only), in the user's words of 2026-12-27: "Add options to auto connect to
//! desktop" and "disconnect after X minute or never"; headlessly in the window of a phone, with a
//! computer on 127.0.0.1.
//!
//! * Unless I disconnected (as before): not after Disconnect.  Every time the app opens: then too,
//!   when it is opened again and when it starts, but not over the phone's own music.  Only when I
//!   tap Connect: never by itself, and the line above the pages has Connect.
//! * The library is left after the chosen minutes, which the line names, and the choice made
//!   for connecting holds afterwards.
//! * Both are in Settings → Network on a phone.

use realhires::musiclib::Track;
use realhires::settings::Settings;
use realhires::{i18n, settings};
use std::time::Duration;

use crate::connidle::Left;
use crate::connidle113::{hidden, wait};
use crate::connmoods258::{office, Office};
use crate::phonelibrary::Stand;
use crate::phonelibrary253::{at, isolate, pair, phone, run, run_until, serve, settle, shows, song, tap_hit, W};
use crate::player::{Page, Player};

const SOON: Duration = Duration::from_millis(700);

/// The app goes to the background and is opened again.
fn opened_again(ctx: &egui::Context, p: &mut Player) {
    for _ in 0..5 {
        hidden(ctx, p);
    }
    wait(ctx, p, Duration::from_millis(100));
}

/// The app is closed and started again.
fn started_again(p: Player) -> (egui::Context, Player) {
    drop(p);
    let ctx = egui::Context::default();
    let p = Player::new(&ctx, settings::load(None), vec![]);
    (ctx, p)
}

#[test]
fn a_phone_connects_and_disconnects_as_chosen_114() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connauto114-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 30)).collect();
    let Office { hub, media: _media, .. } = office(&tmp, &songs);
    let server = serve(&hub, 0, &tmp);
    let link = pair(&hub, &server);
    let location = link.location.clone();
    let ctx = egui::Context::default();
    let (mut p, own) = phone(&ctx, &tmp);
    // (another computer was paired later, and has not been used)
    let other = realhires::remote::Link { name: "Attic PC".into(), location: "http://127.0.0.1:9/description.xml".into(), udn: "uuid:attic".into(), token: "0".repeat(64), ..Default::default() };
    p.state.remote_links = vec![other, link];
    p.go(Page::Home);
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the computer's library", |p| p.connlib.is_connected());
    assert_eq!(p.state.remote_links.iter().map(|l| l.last).collect::<Vec<_>>(), [false, true]);
    let away = |p: &Player| !p.connlib.is_connected() && p.connlib.connecting().is_none();
    let choose = |p: &mut Player, when: &str| {
        p.scanner.cfg.set_value("connect_when", when).unwrap();
        settings::save(&p.scanner.cfg, None).unwrap();
        p.save_state();
    };

    // ---- Unless I disconnected: as before
    assert_eq!(p.scanner.cfg.connect_when, "Unless I disconnected");
    p.disconnect_library();
    opened_again(&ctx, &mut p);
    wait(&ctx, &mut p, SOON);
    assert!(away(&p) && p.state.connected_library.is_empty());

    // ---- Every time the app opens: after Disconnect too, to the computer used last
    choose(&mut p, "Every time the app opens");
    wait(&ctx, &mut p, SOON);
    assert!(away(&p), "not before it is opened again");
    opened_again(&ctx, &mut p);
    run_until(&ctx, &mut p, "the library, opened again", |p| p.connlib.is_connected());
    assert_eq!(p.state.connected_library, location);
    p.disconnect_library();
    p.save_state();
    let (ctx, mut p) = started_again(p);
    run_until(&ctx, &mut p, "the library at the start", |p| p.connlib.is_connected());
    // (it waits for the phone's own music)
    p.disconnect_library();
    p.play_list(vec![own.path.clone()], Some(&own.path), "");
    run_until(&ctx, &mut p, "the phone's song", |p| p.is_playing());
    opened_again(&ctx, &mut p);
    run_until(&ctx, &mut p, "the library to be ready", |p| p.library_stand(&location) == Stand::Ready);
    assert!(p.is_playing() && !p.connlib.is_connected());
    p.disconnect_library();
    p.leave_playing();

    // ---- Only when I tap Connect: Connect is there, and is needed
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the library again", |p| p.connlib.is_connected());
    choose(&mut p, "Only when I tap Connect");
    let (ctx, mut p) = started_again(p);
    p.go(Page::Home);
    wait(&ctx, &mut p, SOON);
    opened_again(&ctx, &mut p);
    wait(&ctx, &mut p, SOON);
    assert!(away(&p) && p.lib.tracks.iter().all(|t| t.path == own.path) && p.connlib.rest.left == Some(Left::Start));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Office PC's library") && shows(&t, "Not connected") && shows(&t, "Connect"), "{t:?}");
    p.go(Page::AllSongs);
    let t = settle(&ctx, &mut p);
    assert!(!shows(&t, "Not connected"), "the phone's own library is in use there: {t:?}");
    p.go(Page::Network(String::new()));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Not connected"), "{t:?}");
    p.go(Page::Home);
    settle(&ctx, &mut p);
    tap_hit(&ctx, &mut p, "connected_button");
    run_until(&ctx, &mut p, "the library with a tap", |p| p.connlib.is_connected());

    // ---- left after the chosen minutes, and then it waits for a tap as well
    p.go(Page::Home);
    p.scanner.cfg.set_value("disconnect_after", "After 1 minute").unwrap();
    (p.connlib.rest.on, p.connlib.rest.soon) = (true, Some(SOON));
    run_until(&ctx, &mut p, "the phone's library", |p| !p.connlib.is_connected());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Disconnected from Office PC") && shows(&t, "No song played for 1 minute."), "{t:?}");
    opened_again(&ctx, &mut p);
    wait(&ctx, &mut p, SOON);
    assert!(away(&p) && p.library_stand(&location) == Stand::Resting);
    assert_eq!([Left::Idle(30).text(), Left::Idle(60).text()], ["No song played for 30 minutes.", "No song played for 1 hour."]);

    // ---- both in the settings, for a phone
    let shown = |name: &str| Settings::field_info().iter().any(|f| f.name == name && f.group == "Network") && settings::PHONE_ONLY.contains(&name);
    assert!(shown("connect_when") && shown("disconnect_after"));
    p.go(Page::Settings);
    p.settings_group = crate::pages::settings_tab_of("Network");
    p.phone.settings_tab = true;
    let t = settle(&ctx, &mut p);
    for text in ["Connect to your computer automatically", "Only when I tap Connect", "Disconnect when no song plays", "After 1 minute"] {
        assert!(shows(&t, text), "{text}: {t:?}");
    }
    assert!(t.iter().all(|(_, r)| r.left() > W || r.right() <= W + 1.0), "{t:?}");
    // (the explanation of one of them fits the screen as well)
    let mut t = run(&ctx, &mut p, vec![egui::Event::PointerMoved(at(&t, "After 1 minute").center())]);
    let is_tip = |s: &str| s.contains("How long no song has played");
    for _ in 0..150 {
        if t.iter().any(|(s, _)| is_tip(s)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        t = run(&ctx, &mut p, vec![]);
    }
    let tip = t.iter().find(|(s, _)| is_tip(s)).unwrap_or_else(|| panic!("no explanation: {t:?}")).1;
    assert!(tip.left() >= 0.0 && tip.right() <= W, "{tip:?}");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
