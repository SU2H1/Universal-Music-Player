//! 2.58 / Android 1.11: the simpler Network page (the tests), after the user's "Current UI is kind
//! of unintuitive" of 2026-12-26; headlessly.
//!
//! * On a phone (412 x 915 points): with no computer paired the box for a code is there at once
//!   and the one for an address is behind a link; with one paired the page is a short list of rows
//!   that all fit the screen, each opening in place; a computer found is one of the rows.
//! * On a computer (1024 x 768): one heading for the devices, with both ways to pair, and the rest
//!   under two more; nothing the page had is missing.

use realhires::remote::Link;
use realhires::settings::Settings;
use realhires::i18n;

use crate::link255::{click, computer, desk_until, firewall};
use crate::phonelibrary253::{at, hit, isolate, phone, row, settle, shows, song, tap, W};
use crate::player::{Page, Player};

/// A computer that a search found (nobody answers at its address).
fn found(name: &str, port: u16) -> realhires::remote::Player {
    let location = format!("http://127.0.0.1:{port}/description.xml");
    realhires::remote::Player { location, name: name.into(), udn: format!("uuid:{name}"), plays: true, ..Default::default() }
}

#[test]
fn the_phones_network_page_is_a_short_list_258() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-netpage258a-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let (mut p, _) = phone(&ctx, &tmp);
    p.net.searched = true; // (nothing is searched for but what the test puts there)

    // ---- no computer yet: the box for the code at once, and the address behind a link
    p.go(Page::Network(String::new()));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Your computer's library") && !shows(&t, "Library in use") && !shows(&t, "Add a Computer…"), "{t:?}");
    assert!(hit(&p, "link_code").bottom() < 300.0, "near the top: {:?}", hit(&p, "link_code"));
    assert!(!shows(&t, "192.168.1.5"), "one box: {t:?}");
    tap(&ctx, &mut p, at(&t, "Use its address instead…").center());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "192.168.1.5") && shows(&t, "A computer on the same network shows up on this page by itself"), "{t:?}");
    p.net.by_address = false;

    // ---- one is found: a row to pair with it
    p.remote.players = vec![found("Office PC (Universal Music Player)", 9)];
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "On this network. Tap to pair it."), "{t:?}");
    tap(&ctx, &mut p, at(&t, "Office PC").center());
    assert!(matches!(&p.page, Page::Network(k) if crate::remotectl::is_remote_key(k).is_some()), "{:?}", p.page);

    // ---- paired: the libraries, Add a Computer… and three more rows, all on one screen
    p.state.remote_links = vec![Link { name: "Office PC".into(), location: "http://127.0.0.1:9/description.xml".into(), udn: "uuid:x".into(), token: "t".into(), key: "k".into(), ..Default::default() }];
    p.remote.players = vec![found("Studio Mac", 10)];
    p.go(Page::Network(String::new()));
    let t = settle(&ctx, &mut p);
    let rows = ["library:own", "library:http://127.0.0.1:9/description.xml", "library:http://127.0.0.1:10/description.xml", "library:add", "library:copy", "library:share", "library:music"];
    let at_y: Vec<f32> = rows.iter().map(|k| row(&p, k).top()).collect();
    assert!(at_y.windows(2).all(|w| w[0] < w[1]), "in this order: {at_y:?}");
    assert!(row(&p, "library:music").bottom() < 720.0, "{at_y:?}");
    for text in ["Library in use", "This phone's library", "Office PC's library", "Studio Mac", "Add a Computer…", "More", "Copy songs from a computer", "Share this phone's library", "Not shared", "Music on other devices", "None was found"] {
        assert!(shows(&t, text), "{text}: {t:?}");
    }
    for text in ["Receive songs over Wi-Fi", "192.168.1.5", "Look Again", "Connect"] {
        assert!(!shows(&t, text), "{text} is folded away: {t:?}");
    }

    // ---- each opens in place, and closes again
    for (row_name, inside) in [("Add a Computer…", "Use its address instead…"), ("Copy songs from a computer", "Receive songs over Wi-Fi"), ("Music on other devices", "Look Again")] {
        for open in [true, false] {
            let t = settle(&ctx, &mut p);
            tap(&ctx, &mut p, at(&t, row_name).center());
            let t = settle(&ctx, &mut p);
            assert_eq!(shows(&t, inside), open, "{row_name}: {t:?}");
            assert!(t.iter().filter(|(s, _)| !s.trim().is_empty()).all(|(_, r)| r.right() <= W), "{t:?}");
        }
    }
    // (what receives songs is open by itself while it is on)
    p.scanner.cfg.receive_songs = true;
    p.receiving.open = None;
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Receive songs over Wi-Fi"), "{t:?}");
    p.scanner.cfg.receive_songs = false;

    // ---- sharing is a setting
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, at(&t, "Share this phone's library").center());
    assert_eq!(p.page, Page::Settings);
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_computers_network_page_has_one_place_for_its_devices_258() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-netpage258b-{}", std::process::id()));
    isolate(&tmp);
    song(&tmp.join("Music"), 1, "One", "Desk Album", 2);
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p: Player = computer(&ctx, &tmp, &cfg, firewall(true, true).0);
    p.net.searched = true;
    p.remote.players = vec![found("Living Room", 10)];
    p.go(Page::Network(String::new()));
    let t = desk_until(&ctx, &mut p, "the page", |_, t| shows(t, "Your devices"));
    for text in ["Show a Code…", "Add a Computer…", "Living Room", "Not paired yet · 127.0.0.1", "Copy songs to a phone", "Look for Phones", "Music on the local network", "Look Again", "Your library is not shared.", "Share My Library…"] {
        assert!(shows(&t, text), "{text}: {t:?}");
    }
    let top = |t: &Vec<(String, egui::Rect)>, s: &str| at(t, s).top();
    assert!(top(&t, "Living Room") < top(&t, "Copy songs to a phone") && top(&t, "Copy songs to a phone") < top(&t, "Music on the local network"), "{t:?}");
    assert!(!shows(&t, "ABCD EFGH") && !shows(&t, "192.168.1.5"), "no box before it is asked for: {t:?}");

    // ---- Add a Computer…: the box for the code, then the one for an address, and away again
    click(&ctx, &mut p, "Add a Computer…");
    let t = desk_until(&ctx, &mut p, "the box", |_, t| shows(t, "ABCD EFGH"));
    assert!(!shows(&t, "192.168.1.5"), "{t:?}");
    click(&ctx, &mut p, "Use its address instead…");
    desk_until(&ctx, &mut p, "the address", |_, t| shows(t, "192.168.1.5"));
    click(&ctx, &mut p, "Add a Computer…");
    desk_until(&ctx, &mut p, "the page without the boxes", |_, t| !shows(t, "ABCD EFGH") && !shows(t, "192.168.1.5"));
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
