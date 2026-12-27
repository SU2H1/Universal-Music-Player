//! 2.59.1 / Android 1.15.1: the songs of a computer's library that are marked instrumental, on the
//! phone (the tests, Rust app only), the user's report of 2026-12-27 "I selected no instrumentals
//! for shuffle but I got it via apk accessing windows"; headlessly in the window of a phone, with
//! the computer of `phonelibrary253.rs`.
//!
//! * While the computer does not tell its marks (an older version, or it is still reading them), a
//!   marked song that would come next is passed over once its lyrics are known, before it begins.
//! * Told, they are left out of shuffle at once and stand on the Instrumental page.
//! * The computer reads them once a device asked for its library, and tells a mark made later.

use std::collections::HashSet;
use std::sync::Arc;

use realhires::connlib::{Data, Marks};
use realhires::lyrics::{sidecar, INSTRUMENTAL_LRC};
use realhires::musiclib::Track;
use realhires::netshare::{self, Library, Titles};
use realhires::playerstate::PlayerState;
use realhires::remote::{self, Hub, Offer};
use realhires::settings::Settings;
use realhires::i18n;

use crate::connlib::Told;
use crate::phonelibrary253::{free_udp_port, isolate, pair, phone, run_until, serve, settle, shows, song};
use crate::player::{Page, Player};

/// The titles of the songs that come after the one that plays, sorted.
fn to_come(p: &Player) -> Vec<String> {
    let mut v: Vec<String> = p.queue.as_ref().unwrap().up_next(99).iter().map(|x| p.lib.track(x).unwrap().title.clone()).collect();
    v.sort();
    v
}

#[test]
fn a_computers_instrumental_songs_are_left_out_on_a_phone_1151() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-conninstr1151a-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two", "Three", "Four", "Five"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 60)).collect();
    for i in [1, 2, 3] {
        std::fs::write(sidecar(&songs[i].path, ".lrc"), INSTRUMENTAL_LRC).unwrap();
    }
    let media = netshare::Server::start(
        netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("instr-media"), covers: Some(tmp.join("pc-covers")) },
        Library::new(&songs, &[], &Titles::default()),
    )
    .unwrap();
    let hub = Hub::new("Office PC", vec![]);
    hub.set_songs(remote::Songs::new(&songs));
    let offer = Offer { generation: 1, media_port: media.port, data: Data::of(&PlayerState::default()), ..Default::default() };
    hub.set_offer(Some(offer.clone()));
    assert!(!hub.library_asked());
    let server = serve(&hub, 0, &tmp);
    let link = pair(&hub, &server);
    let location = link.location.clone();

    let ctx = egui::Context::default();
    let (mut p, _) = phone(&ctx, &tmp);
    p.scanner.cfg.leave_out_instrumental = true;
    p.state.remote_links = vec![link];
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the computer's library", |p| p.connlib.is_connected() && p.lib.tracks.len() == 5);
    assert!(hub.library_asked());
    let far: Vec<String> = songs.iter().map(|s| p.lib.tracks.iter().find(|x| x.title == s.title).unwrap().path.clone()).collect();

    // ---- not told yet: whatever comes next, no marked song is left to begin (the page says that
    //      they are looked for, and with an older version which one is needed)
    p.go(Page::Instrumental);
    let t = settle(&ctx, &mut p);
    assert!(p.instrumental_reading() && shows(&t, "Looking for the songs marked instrumental…"), "{t:?}");
    p.connlib.connected.as_mut().unwrap().marks = Told::No;
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "The songs of Office PC marked instrumental are shown here once it has version 2.59.1 or newer."), "{t:?}");
    p.state.shuffle = "songs".into();
    p.play_list(far.clone(), Some(&far[0]), "Desk Album");
    run_until(&ctx, &mut p, "a song with words next", |p| {
        p.connlib.lyrics.asked(&far[4]) && p.engine.next_path().as_deref() == Some(far[4].as_str())
    });
    p.next();
    assert_eq!(p.now.as_ref().map(|n| n.path.as_str()), Some(far[4].as_str()));

    // ---- told: they are on their page, and out of a new shuffle from its start
    let marked: HashSet<String> = [1, 2, 3].iter().map(|&i| songs[i].path.clone()).collect();
    hub.set_offer(Some(Offer { generation: 2, instrumental: Some(Arc::new(marked)), ..offer.clone() }));
    run_until(&ctx, &mut p, "the marks", |p| p.connlib.connected.as_ref().unwrap().marks == Told::Yes);
    let t = settle(&ctx, &mut p);
    assert!(!p.instrumental_reading() && ["Two", "Three", "Four"].iter().all(|x| shows(&t, x)), "{t:?}");
    assert_eq!((p.instrumental_count(), p.mix_tracks().map(|m| m.len())), (3, Some(2)));
    p.play_list(far.clone(), Some(&far[0]), "Desk Album");
    settle(&ctx, &mut p);
    assert_eq!(p.engine.next_path().as_deref(), Some(far[4].as_str()));

    // ---- a mark taken off there comes back into it
    hub.set_offer(Some(Offer { generation: 3, instrumental: Some(Arc::new([songs[2].path.clone()].into())), ..offer }));
    run_until(&ctx, &mut p, "the new marks", |p| p.connlib.connected.as_ref().is_some_and(|_| p.autolists.instrumental.len() == 1));
    settle(&ctx, &mut p);
    assert_eq!(p.instrumental_songs(), [far[2].clone()]);
    p.play_list(far.clone(), Some(&far[0]), "Desk Album");
    settle(&ctx, &mut p);
    let next: Vec<String> = to_come(&p);
    assert!(next.contains(&"Two".to_string()), "{next:?}");

    // ---- back in the phone's own library: none of them is
    p.disconnect_library();
    run_until(&ctx, &mut p, "its own marks", |p| !p.instrumental_reading());
    assert!(!p.lib.tracks.is_empty() && p.instrumental_songs().is_empty());
    drop(server);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_computer_tells_its_instrumental_songs_1151() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-conninstr1151b-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&tmp.join("Music"), i + 1, t, "Desk Album", 3)).collect();
    let code = |i: usize| netshare::song_hash(&songs[i].path);
    std::fs::write(sidecar(&songs[1].path, ".lrc"), INSTRUMENTAL_LRC).unwrap();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    cfg.theme = "Light".into();
    cfg.share_library = true;
    cfg.remote_control = true;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    p.net.search_target = Some(std::net::SocketAddr::from(([127, 0, 0, 1], free_udp_port())));
    p.play_on.target = p.net.search_target;
    p.net.config = Some(netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-pc"), covers: Some(tmp.join("pc-covers")) });
    p.remote.config = Some(remote::Config { port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-remote"), covers: Some(tmp.join("rc")) });
    run_until(&ctx, &mut p, "the library and its servers", |p| {
        p.lib.tracks.len() == 2 && !p.library_updating() && p.remote.server.is_some() && p.remote.hub.as_ref().is_some_and(|h| h.offer().is_some() && h.songs().path_of(&code(0)).is_some())
    });
    assert!(p.library_offer().unwrap().instrumental.is_none(), "no file is read for it before a device asks");
    let link = pair(p.remote.hub.as_ref().unwrap(), p.remote.server.as_ref().unwrap());
    let base = link.location.trim_end_matches("/description.xml").to_string();
    let ask = |since: Option<u64>| remote::library(&base, &link.token, since, "").unwrap();
    let first = ask(None).unwrap();
    assert_eq!(first.instrumental, Marks::Reading);
    run_until(&ctx, &mut p, "the marks read", |p| p.library_offer().unwrap().instrumental.is_some() && p.remote.hub.as_ref().unwrap().offer() == p.library_offer());
    let then = ask(Some(first.generation)).expect("the library changed");
    assert_eq!(then.instrumental, Marks::Songs(vec![code(1)]));
    assert_eq!(ask(Some(then.generation)), None);

    // ---- Mark as Instrumental on the computer is told too
    std::fs::write(sidecar(&songs[0].path, ".lrc"), INSTRUMENTAL_LRC).unwrap();
    p.scanner.lyrics_touched.push(songs[0].path.clone());
    run_until(&ctx, &mut p, "the new mark offered", |p| p.remote.hub.as_ref().unwrap().offer().is_some_and(|o| o.instrumental.is_some_and(|m| m.len() == 2)));
    let last = ask(Some(then.generation)).unwrap();
    assert_eq!(last.instrumental, Marks::Songs(vec![code(0), code(1)]));
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
