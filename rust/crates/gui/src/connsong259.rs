//! 2.59 / Android 1.12.0: the rest of the ⋯ menu of a song of another computer's library
//! (`connsong.rs`; the tests, Rust app only), after the user's report of 2026-12-26 with a
//! picture of the phone's full-screen player ("limited options for ..."); headlessly and on
//! 127.0.0.1, with the computer of `connmoods258.rs`.
//!
//! * The phone (412 x 915): Pin to Home, Properties… (a page, to read) and Add to Audiobooks in
//!   the full-screen player's menu; the pins are kept with the pairing, by code, apart from the
//!   phone's own, and follow the songs' addresses; an album's; a computer of an older version says
//!   why its audiobooks cannot be changed.
//! * The computer: an audiobook marked on a phone is one for every profile.
//! * A computer that uses the library of another one: the window, and the entries of the menus.

use realhires::connlib::Change;
use realhires::i18n;
use realhires::musiclib::Track;
use realhires::netshare;
use realhires::playerstate;
use realhires::remote::Offer;
use realhires::settings::Settings;

use crate::connmoods258::{office, Office};
use crate::phonelibrary253::{at, free_udp_port, isolate, pair, phone, run_until, serve, settle, shows, song, tap, tap_hit, Texts, W};
use crate::player::{Page, Player};

fn menu(ctx: &egui::Context, p: &mut Player) -> Texts {
    let more = p.full_screen.as_ref().and_then(|f| f.hits.buttons.iter().find(|b| b.0 == "more")).expect("⋯").1.center();
    tap(ctx, p, more);
    settle(ctx, p)
}

/// The items pinned to Home that it shows.
fn pinned(p: &mut Player) -> Vec<String> {
    p.home_grid().into_iter().filter(|t| t.pinned).map(|t| t.item).collect()
}

#[test]
fn the_menu_of_a_computers_song_on_a_phone_259() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connsong259a-{}", std::process::id()));
    isolate(&tmp);
    let mut songs: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 20)).collect();
    songs[0].added = 1_700_049_600_000_000_000;
    let code = |i: usize| netshare::song_hash(&songs[i].path);
    let Office { hub, mut offer, kid, media: _media, .. } = office(&tmp, &songs);
    // (Two is an audiobook there: for Kid too, whose lists the phone uses)
    offer.data.audiobooks.insert(songs[1].path.clone(), true);
    hub.set_offer(Some(offer.clone()));
    let server = serve(&hub, 0, &tmp);
    let mut link = pair(&hub, &server);
    link.profile = kid;
    let location = link.location.clone();

    let ctx = egui::Context::default();
    let (mut p, own) = phone(&ctx, &tmp);
    p.state.remote_links = vec![link];
    let mine = format!("song:{}", own.path);
    p.state.set_home_pinned(&mine, true);
    p.set_audiobooks(&[own.path.clone()], true);
    assert_eq!(pinned(&mut p), [mine.clone()]);

    p.connect_library(&location);
    run_until(&ctx, &mut p, "the computer's library", |p| p.connlib.is_connected());
    settle(&ctx, &mut p);
    let path = |p: &Player, title: &str| p.lib.tracks.iter().find(|t| t.title == title).unwrap().path.clone();
    let (one, two) = (path(&p, "One"), path(&p, "Two"));
    assert_eq!(p.audiobook_songs(), [two.clone()]);
    assert!(p.state.home_pins.is_empty(), "the pins of the phone's own songs are not this library's");

    // ---- the full-screen player's ⋯: Pin to Home
    p.play_list(vec![one.clone()], None, "Desk Album");
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let t = menu(&ctx, &mut p);
    for row in ["Pin to Home", "Go to the album", "Go to the artist", "Properties…", "Add to Audiobooks", "Download to This Phone"] {
        assert!(shows(&t, row) && at(&t, row).right() <= W, "{row}: {t:?}");
    }
    assert!(!shows(&t, "Mark as Instrumental") && !shows(&t, "Delete Song…"), "nothing that changes its files: {t:?}");
    tap(&ctx, &mut p, at(&t, "Pin to Home").center());
    settle(&ctx, &mut p);
    assert_eq!(p.state.home_pins, [format!("song:{one}")]);
    let kept = playerstate::load(None);
    assert_eq!((kept.home_pins.clone(), kept.audiobooks.clone()), (vec![mine.clone()], [(own.path.clone(), true)].into()), "the phone's own");
    assert_eq!(kept.remote_links[0].home.pins, [format!("song:{}", code(0))], "by its code, with the pairing");

    // ---- Properties…: a page to read, over the player
    let t = menu(&ctx, &mut p);
    assert!(shows(&t, "Unpin from Home"), "{t:?}");
    tap(&ctx, &mut p, at(&t, "Properties…").center());
    let t = settle(&ctx, &mut p);
    let added = crate::proptabs::day_text(1_700_049_600.0);
    for text in ["Properties", "Album artist", "Desk Album", "Duration", "0:20", "Date added", &added, "Play count", "Last played", "Never", "Sad", "Tags, lyrics and covers are edited on Office PC."] {
        assert!(t.iter().any(|(s, r)| s.contains(text) && r.right() <= W), "{text}: {t:?}");
    }
    assert!(t.iter().all(|(s, _)| !s.contains("http://") && s != "Quality check"), "{t:?}");
    tap(&ctx, &mut p, egui::pos2(28.0, crate::phone::TOP_BAR / 2.0)); // Back
    settle(&ctx, &mut p);
    assert!(p.connlib.song.is_none() && p.full_screen.is_some());

    // ---- Add to Audiobooks: seen at once, and sent
    let t = menu(&ctx, &mut p);
    hub.take_changes();
    tap(&ctx, &mut p, at(&t, "Add to Audiobooks").center());
    assert_eq!(p.audiobook_songs().len(), 2);
    let mut got = vec![];
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while got.is_empty() {
        assert!(std::time::Instant::now() < until);
        settle(&ctx, &mut p);
        got.extend(hub.take_changes().into_iter().flat_map(|(_, c)| c));
    }
    assert_eq!(got, [Change::Audiobook { code: code(0), choice: Some(true) }]);
    p.toggle_full_screen();

    // ---- an album's ⋯; then the computer's app starts again: the songs have other addresses
    p.go(Page::Album(p.lib.album_of(&one).unwrap().key.clone()));
    settle(&ctx, &mut p);
    tap_hit(&ctx, &mut p, "hero_more");
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, at(&t, "Pin to Home").center());
    settle(&ctx, &mut p);
    let album = format!("album:{}", p.lib.album_of(&one).unwrap().key);
    assert_eq!(pinned(&mut p), [format!("song:{one}"), album.clone()]);
    offer.data.audiobooks.insert(songs[0].path.clone(), true);
    hub.set_offer(Some(Offer { generation: 7, songs_generation: 7, media_port: offer.media_port + 1, ..offer.clone() }));
    run_until(&ctx, &mut p, "the other addresses", |p| p.lib.tracks.iter().all(|t| t.path != one));
    let moved = path(&p, "One");
    assert_eq!(pinned(&mut p), [format!("song:{moved}"), album.clone()]);
    assert_eq!(p.audiobook_songs().len(), 2, "One is still an audiobook");
    p.state.remove_from_home(&format!("song:{moved}"), 5000.0);

    // ---- Disconnect: the phone's own pins and audiobooks; the next time the computer's again
    p.disconnect_library();
    settle(&ctx, &mut p);
    assert_eq!((p.state.home_pins.clone(), p.state.home_removed.len()), (vec![mine.clone()], 0));
    assert_eq!(p.state.audiobooks, [(own.path.clone(), true)].into());
    let home = playerstate::load(None).remote_links[0].home.clone();
    assert_eq!((home.pins, home.removed), (vec![album.clone()], vec![(format!("song:{}", code(0)), 5000.0)]));
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the library again", |p| p.connlib.is_connected());
    settle(&ctx, &mut p);
    assert_eq!(pinned(&mut p), [album]);
    assert_eq!(p.state.home_removed_at(&format!("song:{moved}")), Some(5000.0));

    // ---- a computer of an older version: said, and nothing changes
    p.connlib.connected.as_mut().unwrap().tells_audiobooks = false;
    p.set_audiobooks(&[moved], false);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "The audiobooks of Office PC can be changed here once it has version 2.59.0 or newer."), "{t:?}");
    assert_eq!(p.audiobook_songs().len(), 2);
    p.disconnect_library();
    p.on_exit();
    drop(p);
    server.stop();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn an_audiobook_marked_on_a_phone_is_one_for_every_profile_259() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connsong259b-{}", std::process::id()));
    isolate(&tmp);
    let (mut p, own) = phone(&egui::Context::default(), &tmp);
    let hub = realhires::remote::Hub::new("Office PC", vec![]);
    hub.set_songs(realhires::remote::Songs::new(&[own.clone()]));
    p.remote.hub = Some(hub);
    p.set_profiles_on(true);
    let kid = p.profiles.list.add("Kid", &p.scanner.cfg.clone(), 2.0).unwrap();
    let kid_file = realhires::profiles::profile_dir(&kid).join(playerstate::FILE_NAME);
    let code = netshare::song_hash(&own.path);
    assert!(p.audiobook_songs().is_empty());
    p.apply_library_changes(&kid, &[Change::Audiobook { code: code.clone(), choice: Some(true) }, Change::Like { code: code.clone(), on: true }]);
    assert_eq!(p.audiobook_songs(), [own.path.clone()]);
    assert_eq!(playerstate::load(None).audiobooks, [(own.path.clone(), true)].into());
    assert!(!p.state.is_liked(&own.path) && playerstate::load(Some(&kid_file)).is_liked(&own.path), "the like is Kid's");
    // (alone, it asks nothing of Kid's lists)
    p.apply_library_changes("gone", &[Change::Audiobook { code, choice: None }]);
    assert!(p.audiobook_songs().is_empty() && p.state.audiobooks.is_empty());
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_computer_reads_them_in_a_window_259() {
    use crate::closebuttons::{close_with_x, run, run_until, settle};
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-connsong259c-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 3)).collect();
    let office = office(&tmp, &songs);
    let server = serve(&office.hub, 0, &tmp);
    let mut link = pair(&office.hub, &server);
    link.profile = office.kid.clone();
    let location = link.location.clone();
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    p.net.search_target = Some(std::net::SocketAddr::from(([127, 0, 0, 1], free_udp_port())));
    p.play_on.target = p.net.search_target;
    p.state.remote_links = vec![link];
    settle(&ctx, &mut p);
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the library", |p| p.connlib.is_connected());
    p.go(Page::AllSongs);
    let d = settle(&ctx, &mut p);
    let row = d.texts.iter().rev().find(|(t, r)| t == "One" && r.left() > 200.0).unwrap().1.center();
    let all: Vec<String> = p.lib.tracks.iter().map(|t| t.path.clone()).collect();
    for several in [true, false] {
        p.selected_songs = if several { all.iter().cloned().collect() } else { Default::default() };
        for pressed in [true, false] {
            run(&ctx, &mut p, vec![egui::Event::PointerMoved(row), egui::Event::PointerButton { pos: row, button: egui::PointerButton::Secondary, pressed, modifiers: Default::default() }]);
        }
        let d = settle(&ctx, &mut p);
        let has = |s: &str| d.texts.iter().any(|(t, _)| t == s);
        assert!(has("Add to Audiobooks") && has("Properties…") != several, "{several}: {:?}", d.texts);
        egui::Popup::close_all(&ctx);
        settle(&ctx, &mut p);
    }
    p.open_connected_song(&all[0]);
    let d = settle(&ctx, &mut p);
    assert!(d.texts.iter().any(|(t, _)| t == "Last played"), "{:?}", d.texts);
    close_with_x(&ctx, &mut p, "Properties");
    assert!(p.connlib.song.is_none());
    p.open_connected_song(&all[0]);
    settle(&ctx, &mut p);
    p.disconnect_library();
    settle(&ctx, &mut p);
    assert!(p.connlib.song.is_none());
    p.on_exit();
    drop(p);
    server.stop();
    let _ = std::fs::remove_dir_all(&tmp);
}
