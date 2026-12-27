//! Android 1.15.0, "When pressing 3x3, it should not only play songs on 3x3, it should play songs
//! based on what user clicked on 3x3, like a sudo playlist if you will, curated when pressed"
//! (2026-12-27): a song tapped on a phone's Home plays, and songs of the whole library that go
//! with it follow, in every layout.

use std::collections::HashSet;

use egui::Pos2;
use realhires::i18n;
use realhires::musiclib::Track;

use crate::phonelibrary253::{isolate, phone, run_until, settle, shows, tap};
use crate::player::{shown_queue_name, LibView, Page, Player};

/// 3 genres of 12 artists with 5 songs each, and a book of 3 chapters; every file can be played.
fn library(dir: &std::path::Path, file: &str) -> Vec<Track> {
    let mut tracks = vec![];
    let mut add = |title: String, artist: String, genre: &str| {
        let path = realhires::paths::abspath(&dir.join(format!("{artist} - {title}.flac")).to_string_lossy());
        std::fs::copy(file, &path).unwrap();
        tracks.push(Track { path, title, album: format!("{artist}'s"), artist, genre: genre.into(), duration: 20.0, codec: "flac".into(), sample_rate: 8000, bits: 16, channels: 1, ..Default::default() });
    };
    for genre in ["Jazz", "Techno", "Death Metal"] {
        for a in 0..12 {
            (0..5).for_each(|n| add(format!("{genre} {a} {n}"), format!("{genre} Band {a}"), genre));
        }
    }
    (0..3).for_each(|n| add(format!("Chapter {n}"), "Reader".into(), "Jazz"));
    tracks
}

fn path(p: &Player, title: &str) -> String {
    p.lib.tracks.iter().find(|t| t.title == title).unwrap().path.clone()
}

fn next_titles(p: &Player) -> Vec<String> {
    p.queue.as_ref().unwrap().up_next(500).iter().map(|x| p.lib.track(x).unwrap().title.clone()).collect()
}

fn place(p: &Player, key: &str) -> Pos2 {
    let main = p.phone.main.hit(key).map(|r| r.center());
    main.or_else(|| p.phone.home.iter().find(|(k, _)| k == key).map(|(_, r)| r.center())).unwrap_or_else(|| panic!("{key} is not on Home: {:?}", p.phone.home))
}

#[test]
fn a_song_of_home_brings_songs_like_it_115() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-songslike115-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let (mut p, own) = phone(&ctx, &tmp);
    std::fs::create_dir_all(tmp.join("all")).unwrap();
    p.lib = LibView::new(library(&tmp.join("all"), &own.path));
    let book: Vec<String> = (0..3).map(|n| path(&p, &format!("Chapter {n}"))).collect();
    p.set_audiobooks(&book, true);
    let bad = path(&p, "Jazz 3 1");
    p.state.set_disliked(&bad, true);
    let (jazz, techno) = (path(&p, "Jazz 0 0"), path(&p, "Techno 0 0"));
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    for (i, x) in [&book[1], &techno, &jazz].iter().enumerate() {
        let track = p.lib.track(x).unwrap().clone();
        assert!(p.history.as_ref().unwrap().add_play(&track, clock - 5000.0 + i as f64 * 100.0, 30.0));
    }
    p.history_gen += 1;

    // the taps, each from Home; what plays, and what comes after it
    let press = |p: &mut Player, key: &str, song: &str| -> Vec<String> {
        p.go(Page::Home);
        settle(&ctx, p);
        let at = place(p, key);
        tap(&ctx, p, at);
        run_until(&ctx, p, "the song", |p| p.now.as_ref().is_some_and(|n| n.path == song));
        if p.is_playing() {
            p.toggle_play();
        }
        next_titles(p)
    };
    let of = |list: &[String], genre: &str| list.iter().filter(|t| t.starts_with(genre)).count();

    // ---- the Standard layout's 3 × 3: far more than the grid's three songs, most of them like the one tapped
    let like_jazz = press(&mut p, &format!("song:{jazz}"), &jazz);
    assert_eq!((like_jazz.len(), like_jazz.iter().collect::<HashSet<_>>().len()), (50, 50), "{like_jazz:?}");
    assert!(of(&like_jazz, "Jazz") > 25, "{like_jazz:?}");
    assert!(!like_jazz.iter().any(|t| t == "Jazz 0 0" || t == "Jazz 3 1" || t.starts_with("Chapter")), "neither itself, a disliked song nor a book: {like_jazz:?}");
    assert_eq!(shown_queue_name(&p.queue_name), "Songs like Jazz 0 0");
    let like_techno = press(&mut p, &format!("song:{techno}"), &techno);
    assert!(of(&like_techno, "Techno") > 25, "another song brings another list: {like_techno:?}");
    assert_ne!(press(&mut p, &format!("song:{jazz}"), &jazz), like_jazz, "each tap makes its own list");
    i18n::set_thread_language("日本語");
    assert_eq!(shown_queue_name(&p.queue_name), "「Jazz 0 0」に似た曲");
    i18n::set_thread_language("English");

    // ---- shuffle: the whole library gives way to the list, the genre stays
    p.set_shuffle("library");
    assert_eq!(press(&mut p, &format!("song:{jazz}"), &jazz).len(), 50);
    assert_eq!(p.state.shuffle, "songs");
    p.set_shuffle("genre");
    let same = press(&mut p, &format!("song:{techno}"), &techno);
    assert!(p.state.shuffle == "genre" && of(&same, "Techno") == same.len(), "{same:?}");
    p.set_shuffle("off");

    // ---- a book's chapter goes on with its book; a pinned album opens
    assert_eq!(press(&mut p, &format!("song:{}", book[1]), &book[1]), ["Chapter 2"]);
    assert_eq!(p.queue_name, "Reader's");
    let album = p.lib.album_of(&techno).unwrap().key.clone();
    p.state.set_home_pinned(&format!("album:{album}"), true);
    p.go(Page::Home);
    settle(&ctx, &mut p);
    let at = place(&p, &format!("album:{album}"));
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Album(album));

    // ---- the other layouts: their row of the songs played last does the same
    for (style, key, title) in [("ethical", "played/song:", "Recently Played"), ("skinhead", "played/song:", "Recently Played"), ("mainstream", "song:", "Recent Songs")] {
        p.state.layout.style = style.into();
        p.go(Page::Home);
        let t = settle(&ctx, &mut p);
        assert!(shows(&t, title), "{style}: {t:?}");
        let list = press(&mut p, &format!("{key}{jazz}"), &jazz);
        assert!(list.len() == 50 && of(&list, "Jazz") > 25, "{style}: {list:?}");
        assert_eq!(shown_queue_name(&p.queue_name), "Songs like Jazz 0 0", "{style}");
    }
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
