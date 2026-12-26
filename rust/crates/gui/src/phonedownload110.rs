//! Android 1.10: songs of the computer's library saved on the phone (the tests, Rust app only),
//! the user's ask of 2026-12-26: "When user is connected to their PC via APK, user should be
//! allowed to download songs locally on their phone"; headlessly in the window of a phone (412 x
//! 915 points), with the computer of `phonelibrary253.rs`.
//!
//! * Download to This Phone in the menus of a song, of an album and of chosen songs; the line
//!   above the pages says how far it is and what was saved; the full-screen player's menu says it
//!   in the row itself.
//! * After Disconnect the songs are in the phone's own library, with their lyrics, and play
//!   while the computer is off.
//! * The phone's menus have no such row in its own library, and Android is told to keep the app
//!   running only while songs come.

use realhires::connlib::Data;
use realhires::lyrics::sidecar;
use realhires::musiclib::Track;
use realhires::netshare::{self, Library, Titles};
use realhires::playerstate::PlayerState;
use realhires::remote::{self, Hub, Offer};
use realhires::{download, i18n};

use crate::phonelibrary253::{at, free_udp_port, isolate, pair, phone, run_until, serve, settle, shows, song, tap, tap_hit, W};
use crate::player::{Page, Player};

const ROW: &str = "Download to This Phone";

fn full_screen_menu(ctx: &egui::Context, p: &mut Player) -> Vec<(String, egui::Rect)> {
    let more = p.full_screen.as_ref().and_then(|f| f.hits.buttons.iter().find(|b| b.0 == "more")).expect("⋯").1.center();
    tap(ctx, p, more);
    settle(ctx, p)
}

#[test]
fn a_computers_songs_are_saved_on_the_phone_110() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phonedownload110-{}", std::process::id()));
    isolate(&tmp);
    let mut songs: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 20)).collect();
    songs.push(song(&tmp.join("PC2"), 1, "Other", "Other Album", 20));
    std::fs::write(sidecar(&songs[0].path, ".lrc"), "[00:00.50]The first line\n").unwrap();
    let media = netshare::Server::start(
        netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("download-media"), covers: Some(tmp.join("pc-covers")) },
        Library::new(&songs, &[], &Titles::default()),
    )
    .unwrap();
    let hub = Hub::new("Office PC (Universal Music Player)", vec![]);
    hub.set_songs(remote::Songs::new(&songs));
    hub.set_offer(Some(Offer { generation: 1, media_port: media.port, data: Data::of(&PlayerState::default()), history: None, ..Default::default() }));
    let server = serve(&hub, 0, &tmp);
    let link = pair(&hub, &server);
    let location = link.location.clone();

    let ctx = egui::Context::default();
    let (mut p, own) = phone(&ctx, &tmp);
    p.state.remote_links = vec![link];

    // ---- the phone's own library: nothing to download
    p.play_list(vec![own.path.clone()], None, "Mine");
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let t = full_screen_menu(&ctx, &mut p);
    assert!(shows(&t, "Properties…") && !shows(&t, ROW), "{t:?}");
    p.toggle_full_screen();
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the computer's library", |p| p.connlib.is_connected() && p.lib.tracks.len() == 4);
    let of = |p: &Player, title: &str| p.lib.tracks.iter().find(|t| t.title == title).unwrap().path.clone();
    let (one, other) = (of(&p, "One"), of(&p, "Other"));

    // ---- the song that plays, from the full-screen player's menu, which says how it stands
    p.play_list(vec![other.clone()], None, "Other Album");
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let t = full_screen_menu(&ctx, &mut p);
    assert!(at(&t, ROW).right() <= W, "{t:?}");
    tap(&ctx, &mut p, at(&t, ROW).center());
    run_until(&ctx, &mut p, "the song", |p| p.downloading.progress().saved == 1);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "On This Phone") && !shows(&t, ROW), "the menu is still open: {t:?}");
    let music = tmp.join("Music");
    let saved = music.join("Desk Band/Other Album/01 Other.flac");
    assert_eq!(std::fs::read(&saved).unwrap(), std::fs::read(&songs[3].path).unwrap(), "the same file");
    p.toggle_full_screen();
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "1 song was saved on this phone") && shows(&t, "They are in this phone's own library"), "{t:?}");
    assert!(p.phone.hit("download_button").unwrap().right() <= W);
    tap_hit(&ctx, &mut p, "download_button");
    let t = settle(&ctx, &mut p);
    assert!(!shows(&t, "1 song was saved on this phone"), "{t:?}");

    // ---- an album, from its page: the line says how far it is, and the app is kept running
    p.go(Page::Album(p.lib.album_of(&one).unwrap().key.clone()));
    settle(&ctx, &mut p);
    tap_hit(&ctx, &mut p, "hero_more");
    let t = settle(&ctx, &mut p);
    let row = at(&t, ROW).center();
    tap(&ctx, &mut p, row);
    assert!(p.downloading.progress().of == 3 && p.downloading.progress().error.is_empty(), "{:?}", p.downloading.progress());
    run_until(&ctx, &mut p, "the album", |p| !p.downloading.running());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "3 songs were saved on this phone") && !shows(&t, ROW), "{t:?}");
    assert!(p.receive_told().is_none_or(|(_, title, _)| title.is_empty()), "{:?}", p.receive_told());
    assert_eq!(std::fs::read_to_string(music.join("Desk Band/Desk Album/01 One.lrc")).unwrap().trim(), "[00:00.50]The first line");

    // ---- again: they are here already
    p.download_songs(&[one.clone(), other.clone()]);
    run_until(&ctx, &mut p, "the end", |p| !p.downloading.running());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "2 songs are on this phone already"), "{t:?}");
    tap_hit(&ctx, &mut p, "download_button");

    // ---- the phone has no music folder: why it stopped, and Try Again
    std::fs::remove_dir_all(music.join("Desk Band/Desk Album")).unwrap();
    p.scanner.cfg.library_folders.clear();
    p.download_songs(&[one.clone()]);
    run_until(&ctx, &mut p, "the end", |p| !p.downloading.running());
    assert_eq!(p.downloading.progress().error, download::NO_LIBRARY);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "The download stopped") && shows(&t, "Songs need a music folder") && shows(&t, "Try Again"), "{t:?}");
    let (again, close) = (p.phone.hit("download_button").unwrap(), p.phone.hit("download_close").unwrap());
    assert!(again.right() <= close.left() && close.right() <= W, "{again:?}, {close:?}");
    p.scanner.cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    tap_hit(&ctx, &mut p, "download_button");
    run_until(&ctx, &mut p, "the song", |p| p.downloading.progress().saved == 1 && !p.downloading.running());

    // ---- Disconnect: the songs are the phone's own, with the lyrics, and play without the computer
    p.disconnect_library();
    drop((server, media));
    run_until(&ctx, &mut p, "the phone's library", |p| p.lib.tracks.len() == 3 && !p.library_updating());
    let mut titles: Vec<String> = p.lib.tracks.iter().map(|t| t.title.clone()).collect();
    titles.sort();
    assert_eq!(titles, ["My Own", "One", "Other"]);
    let mine = of(&p, "One");
    assert!(!mine.starts_with("http"), "{mine}");
    p.play_list(vec![mine], None, "Desk Album");
    run_until(&ctx, &mut p, "the song and its lyrics", |p| p.is_playing() && p.lyrics_of_now().is_some());
    let _ = std::fs::remove_dir_all(&tmp);
}
