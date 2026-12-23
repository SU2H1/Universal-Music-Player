//! 2.39 in the egui player (the user's ask of 2026-12-22 to make shuffle work like YouTube
//! Music's), headlessly: skipping songs of a genre brings fewer of them, and what is liked or
//! heard to the end more like it; a song the user moved in Up Next stays where it was put; a
//! shuffle never starts with a disliked song; and No repeats within N songs still knows after a
//! restart what was played.

use realhires::moods::Mood;
use realhires::musiclib::{self, Track};
use realhires::playerstate;
use realhires::settings::Settings;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::Player;

pub(crate) fn isolate(tmp: &Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(realhires::genremap::ENV, tmp.join("genremap.json"));
    realhires::genremap::reload();
}

pub(crate) const SONGS: usize = 40;

pub(crate) fn is_jazz(n: usize) -> bool {
    n % 2 == 0
}

/// 40 songs of 40 artists, every other one Jazz, the rest Techno.
pub(crate) fn make_songs(dir: &Path) -> Vec<String> {
    std::fs::create_dir_all(dir).unwrap();
    let first = dir.join("first.flac");
    let made = Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=330:sample_rate=8000:duration=30"])
        .arg(&first)
        .status()
        .unwrap();
    assert!(made.success());
    let out = (0..SONGS)
        .map(|n| {
            let to = dir.join(format!("{n:02}.flac"));
            let status = Command::new(realhires::probe::tool("ffmpeg"))
                .args(["-v", "error", "-y", "-i"])
                .arg(&first)
                .args(["-c", "copy", "-metadata", &format!("title=Song {n}"), "-metadata", &format!("artist=Artist {n}")])
                .args(["-metadata", if is_jazz(n) { "genre=Jazz" } else { "genre=Techno" }])
                .arg(&to)
                .status()
                .unwrap();
            assert!(status.success());
            realhires::paths::abspath(&to.to_string_lossy())
        })
        .collect();
    std::fs::remove_file(first).unwrap();
    out
}

pub(crate) fn frame(ctx: &egui::Context, p: &mut Player) {
    let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 768.0));
    let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
    ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
}

pub(crate) fn start(ctx: &egui::Context, cfg: &Settings) -> Player {
    let mut p = Player::new(ctx, cfg.clone(), vec![]);
    let t0 = Instant::now();
    while p.lib.tracks.len() != SONGS || p.library_updating() {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for the library");
        frame(ctx, &mut p);
        std::thread::sleep(Duration::from_millis(15));
    }
    p
}

#[test]
fn shuffle_239_follows_what_the_user_skips_and_likes() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-shuffle239-{}", std::process::id()));
    isolate(&tmp);
    let paths = make_songs(&tmp.join("Music"));
    let number = |p: &str| paths.iter().position(|x| x == p).unwrap();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = start(&ctx, &cfg);
    let up = |p: &Player| p.queue.as_ref().unwrap().up_next(100);
    // how early the techno songs come: their mean place in an order, and in Up Next
    let place = |order: Vec<String>| {
        let places: Vec<usize> = order.iter().enumerate().filter(|(_, x)| !is_jazz(number(x))).map(|(i, _)| i).collect();
        places.iter().sum::<usize>() as f64 / places.len() as f64
    };
    let techno = |p: &Player| place(up(p));
    // ... and on average over 100 draws, since how far one draw's songs move is up to chance
    // (a draw that has them late already moves them little)
    let on_average = |p: &mut Player| {
        let w = p.weigher(None);
        (0..100).map(|seed| place(w.arrange(paths[1..].to_vec(), &[], seed))).sum::<f64>() / 100.0
    };

    // ---- techno skipped again and again in this sitting, as the play history has it
    p.set_shuffle("library");
    p.play_list(paths.clone(), Some(&paths[0]), "Library");
    assert_eq!(up(&p).len(), SONGS - 1);
    let (before, order) = (techno(&p), up(&p));
    let average = on_average(&mut p);
    let skipped: Vec<Track> = [1, 3, 5, 7, 9].iter().map(|n| p.lib.track(&paths[*n]).unwrap().clone()).collect();
    let now = crate::foryou::now();
    for (i, t) in skipped.iter().enumerate() {
        assert!(p.history.as_ref().unwrap().add_play(t, now - 60.0 + i as f64 * 5.0, 2.0));
    }
    p.history_gen += 1;
    p.shuffle_adapts(None);
    assert!(techno(&p) > before, "techno at {before} before, at {} after the skips", techno(&p));
    let average_skipped = on_average(&mut p);
    assert!(average_skipped > average + 2.0, "techno at {average} before, at {average_skipped} after the skips, on average");
    assert_eq!(p.queue.as_ref().unwrap().current(), Some(paths[0].as_str()), "the song playing plays on");
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v
    };
    assert_eq!(sorted(up(&p)), sorted(order), "the same songs, in another order");
    // the engine was told the song that follows now
    assert_eq!(p.engine.next_path().as_deref(), Some(up(&p)[0].as_str()));

    // ---- a techno song liked: they come nearer again
    let skips = techno(&p);
    p.toggle_like(&paths[11]);
    assert!(techno(&p) <= skips, "{skips} -> {}", techno(&p));
    let liked = on_average(&mut p);
    assert!(liked < average_skipped, "{average_skipped} -> {liked} on average");

    // ---- disliked: gone from Up Next at once
    let next = up(&p)[0].clone();
    p.toggle_dislike(&next);
    assert!(!up(&p).contains(&next));
    p.toggle_dislike(&next);

    // ---- a song moved in Up Next: the order is the user's from then on
    p.queue.as_mut().unwrap().move_upcoming(12, 2);
    let theirs = up(&p);
    p.toggle_like(&paths[13]);
    assert_eq!(up(&p), theirs);

    // ---- a shuffle never starts with a disliked song
    for path in &paths[4..] {
        p.state.set_disliked(path, true);
    }
    for _ in 0..12 {
        p.play_list(paths.clone(), None, "Library");
        assert!(number(p.queue.as_ref().unwrap().current().unwrap()) < 4);
    }
    for path in &paths[4..] {
        p.state.set_disliked(path, false);
    }

    // ---- no repeats within 10 songs, after a restart too
    p.set_shuffle_gap(10);
    p.save_state();
    drop(p);
    let mut p = start(&ctx, &cfg);
    p.moods.analysed = std::sync::Arc::new(std::collections::HashMap::<String, Mood>::new());
    p.play_list(paths.clone(), Some(&paths[0]), "Library");
    let order = up(&p);
    assert_eq!(order.len(), SONGS - 1);
    let late: Vec<usize> = sorted(order[SONGS - 6..].to_vec()).iter().map(|x| number(x)).collect();
    assert_eq!(late, [1, 3, 5, 7, 9], "played last before the restart: they come last");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
