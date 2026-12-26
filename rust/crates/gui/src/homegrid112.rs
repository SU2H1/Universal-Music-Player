//! Android 1.12.0, "For 3x3 one song per album" (2026-12-26): Home's grid shows of each album the
//! song played last, and nothing of an album that is pinned there already.

use realhires::i18n;
use realhires::musiclib::Track;

use crate::phonelibrary253::{isolate, phone};
use crate::player::{LibView, Player};

fn play(p: &mut Player, title: &str, at: f64) {
    let track = p.lib.tracks.iter().find(|t| t.title == title).unwrap().clone();
    assert!(p.history.as_ref().unwrap().add_play(&track, at, 30.0));
    p.history_gen += 1;
}

fn titles(p: &mut Player) -> Vec<String> {
    p.home_grid().into_iter().map(|t| t.title).collect()
}

#[test]
fn homes_grid_has_one_song_of_each_album_112() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-homegrid112-{}", std::process::id()));
    isolate(&tmp);
    let (mut p, _) = phone(&egui::Context::default(), &tmp);
    let track = |title: &str, album: &str| Track { path: format!("/m/{title}.flac"), title: title.into(), artist: "Desk Band".into(), album: album.into(), duration: 60.0, ..Default::default() };
    let mut tracks = vec![track("Red 1", "Red"), track("Red 2", "Red"), track("Blue", "Blue"), track("Loose 1", ""), track("Loose 2", "")];
    for a in 0..30 {
        tracks.extend((0..2).map(|n| track(&format!("Many {a} {n}"), &format!("Many {a}"))));
    }
    tracks.extend((0..250).map(|n| track(&format!("Long {n}"), "Long")));
    p.lib = LibView::new(tracks);
    let red = format!("album:{}", p.lib.album_of("/m/Red 1.flac").unwrap().key);
    for (i, title) in ["Red 1", "Blue", "Loose 1", "Loose 2", "Red 2"].iter().enumerate() {
        play(&mut p, title, 100.0 + i as f64);
    }
    // the one played last of each album; songs without an album are not one album
    assert_eq!(titles(&mut p), ["Red 2", "Loose 2", "Loose 1", "Blue"]);

    // ---- what is pinned stays, two songs of one album too, and stands for its album
    p.state.set_home_pinned("song:/m/Red 1.flac", true);
    assert_eq!(titles(&mut p), ["Red 1", "Loose 2", "Loose 1", "Blue"]);
    p.state.set_home_pinned("song:/m/Red 2.flac", true);
    assert_eq!(titles(&mut p), ["Red 1", "Red 2", "Loose 2", "Loose 1", "Blue"]);
    p.state.home_pins = vec![red.clone(), "song:/m/Loose 1.flac".into()];
    assert_eq!(titles(&mut p), ["Red", "Loose 1", "Loose 2", "Blue"]);

    // ---- taken off Home: no other song of it takes its place until one is played again
    p.state.remove_from_home(&red, 200.0);
    assert_eq!(titles(&mut p), ["Loose 1", "Loose 2", "Blue"]);
    play(&mut p, "Red 1", 300.0);
    assert_eq!(titles(&mut p), ["Loose 1", "Red 1", "Loose 2", "Blue"]);
    p.state.remove_from_home("song:/m/Red 1.flac", 400.0);
    p.state.remove_from_home("song:/m/Loose 1.flac", 400.0);
    assert_eq!(titles(&mut p), ["Loose 2", "Blue"], "one song without an album says nothing of the others");

    // ---- its three pages, however many songs of few albums were played in between
    for i in 0..60 {
        play(&mut p, &format!("Many {} {}", i / 2, i % 2), 500.0 + i as f64);
    }
    assert_eq!(titles(&mut p), (3..30).rev().map(|a| format!("Many {a} 1")).collect::<Vec<_>>());
    for i in 0..250 {
        play(&mut p, &format!("Long {i}"), 600.0 + i as f64);
    }
    let shown = titles(&mut p);
    assert_eq!((shown.len(), shown[0].as_str(), shown[1].as_str()), (crate::phonehome::HOME_GRID, "Long 249", "Many 29 1"));
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
