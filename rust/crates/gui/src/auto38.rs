//! APK 1.1, Android Auto (issue #13 item 38; `androidauto.rs`; the test, Rust app only): the
//! library as the car browses it (four tabs: Recently Played, Playlists, Albums, Artists; albums
//! that open and play, their songs; the covers made already), written where `Auto.java` reads it,
//! and what the car asks for: an album from one of its songs, a playlist, an artist (also through
//! the media controls, as the phone hands it over), voice commands, and the message for an item
//! that is gone or words that match nothing.

use egui::{pos2, vec2, Rect};
use realhires::json::Value;
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::mediacontrols::Asked;
use crate::player::Player;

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
}

fn run(ctx: &egui::Context, p: &mut Player) {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(412.0, 915.0))), ..Default::default() };
    ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn song(dir: &std::path::Path, n: usize, title: &str, artist: &str, album: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let path = realhires::paths::abspath(&dir.join(format!("0{n} {title}.flac")).to_string_lossy());
    let src = format!("sine=frequency={}:sample_rate=8000:duration=20", 300 + 60 * n);
    let meta = [format!("title={title}"), format!("artist={artist}"), format!("album={album}"), format!("track={n}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&path);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    path
}

fn playing(p: &Player) -> String {
    p.now.as_ref().map(|n| n.path.clone()).unwrap_or_default()
}

fn titles(items: &[crate::androidauto::Item]) -> Vec<&str> {
    items.iter().map(|i| i.title.as_str()).collect()
}

#[test]
fn android_auto_browses_and_plays_38() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-auto38-{}", std::process::id()));
    isolate(&tmp);
    // the tree goes into the data folder (XDG_DATA_HOME on Linux, as on Android)
    let data_before = std::env::var_os("XDG_DATA_HOME");
    std::env::set_var("XDG_DATA_HOME", tmp.join("data"));
    let desk = tmp.join("Music").join("Desk Album");
    let night = tmp.join("Music").join("Night Album");
    std::fs::create_dir_all(&desk).unwrap();
    // Desk Album has a folder picture, Night Album none
    assert!(Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=64x64", "-frames:v", "1", &desk.join("folder.png").to_string_lossy()])
        .status()
        .unwrap()
        .success());
    let one = song(&desk, 1, "One", "Desk Band", "Desk Album");
    let two = song(&desk, 2, "Two", "Desk Band", "Desk Album");
    let three = song(&night, 1, "Three", "Other Band", "Night Album");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());
    p.new_playlist("Road Trip", &[three.clone(), one.clone()]);

    // ---- the tree: four tabs, the albums by name, their songs, the playlist, the artists
    let tree = p.auto_tree();
    let root = tree.node("root").unwrap();
    assert_eq!(titles(root), ["Recently Played", "Playlists", "Albums", "Artists"]);
    assert!(root.iter().all(|t| t.browse && !t.play), "tabs open, they do not play");
    let albums = tree.node("albums").unwrap();
    assert_eq!(titles(albums), ["Desk Album", "Night Album"]);
    assert!(albums.iter().all(|a| a.browse && a.play && !a.art.is_empty()), "{albums:?}");
    assert_eq!(albums[0].subtitle, "Desk Band");
    let desk_id = albums[0].id.clone();
    let songs = tree.node(&desk_id).unwrap();
    assert_eq!(titles(songs), ["One", "Two"]);
    assert!(songs.iter().all(|s| s.play && !s.browse));
    assert_eq!(songs[1].id, format!("{desk_id}|1"));
    assert!(!desk_id.contains('\0'), "ids carry no NUL: {desk_id:?}");
    let lists = tree.node("playlists").unwrap();
    assert_eq!((titles(lists), lists[0].subtitle.as_str()), (vec!["Road Trip"], "2 songs"));
    assert_eq!(titles(tree.node(&lists[0].id).unwrap()), ["Three", "One"]);
    let artists = tree.node("artists").unwrap();
    assert_eq!(titles(artists), ["Desk Band", "Other Band"]);
    assert_eq!(titles(tree.node(&artists[1].id).unwrap()), ["Night Album"], "an artist opens its albums");
    assert!(tree.texts.iter().any(|(k, t)| *k == "not_running" && t.contains("Open Universal Music Player on your phone")));

    // ---- written where Auto.java reads it; a cover made already goes with its album
    // (only where the data folder follows XDG_DATA_HOME, as on Android: on macOS and Windows
    // it is the user's own folder, and a test writes nothing there)
    if cfg!(any(target_os = "linux", target_os = "android")) {
        let size = p.covers.grid_px();
        crate::androidauto::write(&tree, size, &[p.lib.album_paths[p.lib.album_index[&p.lib.albums[0].key]].clone()]).unwrap();
        let path = crate::androidauto::tree_path();
        assert_eq!(path, tmp.join("data").join("realhires").join("android-auto.json"));
        let json = realhires::json::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let nodes = json.get("nodes").unwrap();
        let written = |id: &str| match nodes.get(id) {
            Some(Value::Array(v)) => v.clone(),
            other => panic!("{id}: {other:?}"),
        };
        let desk_written = written("albums").into_iter().find(|a| a.get("title").and_then(Value::as_str) == Some("Desk Album")).unwrap();
        let art = desk_written.get("art").and_then(Value::as_str).expect("Desk Album's cover");
        assert!(realhires::covers::cache_dir().join(art).metadata().is_ok_and(|m| m.len() > 0), "the cover file {art}");
        let night_written = written("albums").into_iter().find(|a| a.get("title").and_then(Value::as_str) == Some("Night Album")).unwrap();
        assert!(night_written.get("art").is_none(), "no picture: no cover");
        assert_eq!(desk_written.get("kids").and_then(Value::as_str), Some("list"));
        assert_eq!(written("root")[2].get("kids").and_then(Value::as_str), Some("grid"), "albums as a grid");
        assert_eq!(written(&desk_id).len(), 2);
        assert!(json.get("texts").and_then(|t| t.get("not_running")).is_some());
    }

    // ---- what the car asks for
    assert!(p.auto_play(&format!("{desk_id}|1")));
    run_until(&ctx, &mut p, "Two", |p| playing(p) == two);
    assert!(p.auto_play(&lists[0].id));
    run_until(&ctx, &mut p, "the playlist", |p| playing(p) == three);
    assert!(!p.auto_play("album:gone"), "an item that is gone");
    assert!(p.auto.said.as_deref().is_some_and(|s| s.contains("no longer in the library")), "{:?}", p.auto.said);
    // through the media controls, as the phone hands it over
    assert!(p.auto_play(&desk_id));
    run_until(&ctx, &mut p, "the album", |p| playing(p) == one);
    p.media.press(Asked::PlayItem(artists[1].id.clone()));
    run_until(&ctx, &mut p, "the artist", |p| playing(p) == three);
    // voice: an album, a song's title, nothing found, no words
    p.media.press(Asked::Search("desk".into()));
    run_until(&ctx, &mut p, "the album by voice", |p| playing(p) == one);
    assert!(p.auto_search("TWO"));
    run_until(&ctx, &mut p, "the song by voice", |p| playing(p) == two);
    p.auto.said = None;
    assert!(!p.auto_search("zzz"));
    assert!(p.auto.said.as_deref().is_some_and(|s| s.contains("“zzz”")), "{:?}", p.auto.said);
    assert!(p.auto_search(""), "no words: plays on");
    match data_before {
        Some(v) => std::env::set_var("XDG_DATA_HOME", v),
        None => std::env::remove_var("XDG_DATA_HOME"),
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
