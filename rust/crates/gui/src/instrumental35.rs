//! Issue #13 item 35 in the player (the test), headlessly: Leave out instrumental songs keeps the
//! songs marked instrumental out of shuffle, the For You mixes and the month's playlist, follows
//! a mark made while songs play, and is a setting of each profile, off by default.

use realhires::lyrics::Status;
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::time::{Duration, Instant};

use crate::player::Player;

fn run(ctx: &egui::Context, p: &mut Player) {
    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1024.0, 768.0))), ..Default::default() };
    ctx.run_ui(raw, |ui| p.ui(ui)).drop_without_applying_deltas();
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
        run(ctx, p);
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Which of the songs (0 to 5) come after the current one.
fn to_come(p: &Player, files: &[String]) -> Vec<usize> {
    let mut v: Vec<usize> =
        p.queue.as_ref().expect("a queue").up_next(99).iter().map(|x| files.iter().position(|f| f == x).unwrap()).collect();
    v.sort();
    v
}

#[test]
fn instrumental_35_stays_out_of_shuffle_and_the_mixes() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-instrumental35-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let files: Vec<String> = (0..6)
        .map(|n| {
            let out = music.join(format!("{n}.flac")).to_string_lossy().into_owned();
            let src = format!("sine=frequency={}:sample_rate=8000:duration=30", 300 + 40 * n);
            let tags = [format!("title=Song {n}"), "artist=Band".into(), "album=Album".into(), format!("track={}", n + 1)];
            let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
            tags.iter().for_each(|m| args.extend(["-metadata", m.as_str()]));
            args.push(&out);
            assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
            realhires::paths::abspath(&out)
        })
        .collect();
    let mark = |n: usize| std::fs::write(music.join(format!("{n}.lrc")), realhires::lyrics::INSTRUMENTAL_LRC).unwrap();
    mark(1);
    mark(4);
    assert_eq!(realhires::lyrics::read_lyrics_file(&files[1]).map(|x| x.0), Some(Status::Instrumental));

    let ctx = egui::Context::default();
    let mut cfg = Settings::default();
    assert!(!cfg.leave_out_instrumental, "off until it is turned on");
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 6 && !p.library_updating());

    // ---- off: every song comes in shuffle and may be in a mix
    p.state.shuffle = "songs".into();
    p.play_list(files.clone(), Some(&files[0]), "Album");
    run(&ctx, &mut p);
    assert_eq!(to_come(&p, &files), [1, 2, 3, 4, 5]);
    assert!(p.mix_tracks().is_none_or(|v| v.len() == 6));

    // ---- turned on while songs play: the marks are read, and the marked songs leave
    p.change_settings(|c| c.leave_out_instrumental = true);
    run_until(&ctx, &mut p, "the marked songs left out", |p| to_come(p, &files) == [2, 3, 5]);
    let mixable: Vec<String> = p.mix_tracks().unwrap().iter().map(|t| t.path.clone()).collect();
    assert_eq!(mixable.len(), 4);
    assert!(!mixable.contains(&files[1]) && !mixable.contains(&files[4]));
    assert!(realhires::settings::load(None).leave_out_instrumental, "kept");

    // a song marked meanwhile follows, and one chosen by hand plays all the same
    mark(5);
    p.scanner.lyrics_touched.push(files[5].clone());
    run_until(&ctx, &mut p, "the song just marked", |p| to_come(p, &files) == [2, 3]);
    p.play_list(files.clone(), Some(&files[4]), "Album");
    run(&ctx, &mut p);
    assert_eq!(p.queue.as_ref().unwrap().current(), Some(files[4].as_str()));
    assert_eq!(to_come(&p, &files), [0, 2, 3]);

    // the Instrumental playlist still lists and plays them
    let mut listed = p.instrumental_songs();
    listed.sort();
    assert_eq!(listed, [files[1].clone(), files[4].clone(), files[5].clone()]);
    p.play_list(listed, Some(&files[1]), "Instrumental");
    run(&ctx, &mut p);
    assert_eq!(to_come(&p, &files), [4, 5]);

    // ---- off again: they are back
    p.play_list(files.clone(), Some(&files[0]), "Album");
    p.change_settings(|c| c.leave_out_instrumental = false);
    run_until(&ctx, &mut p, "every song back", |p| to_come(p, &files) == [1, 2, 3, 4, 5]);
    assert!(p.mix_tracks().is_none_or(|v| v.len() == 6));

    // ---- Japanese
    i18n::set_thread_language("日本語");
    assert_ne!(i18n::tr("Leave out instrumental songs"), "Leave out instrumental songs");
    i18n::set_thread_language("en");
    std::env::remove_var(realhires::trash::TRASH_ENV);
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
