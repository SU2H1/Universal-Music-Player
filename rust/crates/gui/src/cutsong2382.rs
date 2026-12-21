//! 2.38.2 in the egui player (the test): a song whose file is cut off in the middle plays what
//! is there and the queue goes on as before, and now the LCD says that it ended early, the log
//! holds how far it came, and the next song plays on undisturbed; a whole song says nothing.
//! With the gapless join and without it.

use std::time::{Duration, Instant};

use egui::{pos2, vec2, Rect};
use realhires::settings::Settings;
use realhires::{applog, musiclib, playerror as pe, playerstate};

use crate::player::Player;

fn song(dir: &std::path::Path, n: usize, title: &str, seconds: f64, rate: u32) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{n:02} {title}.flac")).to_string_lossy().into_owned();
    let src = format!("anoisesrc=r={rate}:c=pink:a=0.2:d={seconds}");
    let (title, track) = (format!("title={title}"), format!("track={n}"));
    let args = ["-v", "error", "-y", "-f", "lavfi", "-i", &src, "-metadata", &title, "-metadata", "artist=Band", "-metadata", "album=Tape", "-metadata", &track, &out];
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

fn frame(ctx: &egui::Context, p: &mut Player) -> Vec<String> {
    fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut texts = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
    out.drop_without_applying_deltas();
    texts
}

fn wait(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}: {:?} {:?}", p.now.as_ref().map(|n| &n.path), p.lcd_note);
        frame(ctx, p);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_song_that_ends_early_says_so_and_the_queue_goes_on() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-cutsong-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let logs = tmp.join("logs");
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(applog::LOGS_ENV, &logs);
    applog::use_folder(None);
    let music = tmp.join("Music");
    let cut = song(&music, 1, "Cut", 6.0, 44_100);
    let joined = song(&music, 2, "Joined", 1.0, 44_100); // follows gaplessly
    let other = song(&music, 3, "Other", 30.0, 48_000); // another rate: opened anew
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    wait(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());
    // the file was whole when the library read it, and lost its second half since
    let whole = std::fs::read(&cut).unwrap();
    std::fs::write(&cut, &whole[..whole.len() / 2]).unwrap();
    let mine = || applog::read_entries(&logs, 1000, |e| e.source == "playback" && e.message.starts_with(&cut));

    for list in [vec![cut.clone(), joined.clone(), other.clone()], vec![cut.clone(), other.clone()]] {
        let logged = mine().len();
        p.play_list(list.clone(), Some(&cut), "Tape");
        wait(&ctx, &mut p, "the note", |p| p.lcd_note.is_some());
        let (text, _, entry) = p.lcd_note.clone().unwrap();
        assert_eq!(text, pe::CUT_SENTENCE);
        assert!(p.message.is_none());
        let entries = mine();
        assert_eq!(entries.len(), logged + 1, "logged once");
        let e = entries.iter().find(|e| e.time == entry).expect("a click on the note opens its log entry");
        assert!(e.message.contains(" s of 6.0 s."), "{}", e.message);
        wait(&ctx, &mut p, "the next song", |p| p.now.as_ref().is_some_and(|n| n.path == list[1]));
        let texts = frame(&ctx, &mut p);
        assert!(texts.iter().any(|t| t == pe::CUT_SENTENCE || t == pe::CUT_CAUSE || t.starts_with("The last song ended")), "{texts:?}");
        // the whole song after it ends without a note
        p.lcd_note = None;
        wait(&ctx, &mut p, "the last song", |p| p.now.as_ref().is_some_and(|n| n.path == other));
        assert!(p.lcd_note.is_none(), "{:?}", p.lcd_note);
    }

    // the note goes by itself, and the song playing plays on
    p.show_note("A note.".into(), String::new());
    assert!(frame(&ctx, &mut p).iter().any(|t| t == "A note."));
    p.lcd_note.as_mut().unwrap().1 = Instant::now();
    assert!(!frame(&ctx, &mut p).iter().any(|t| t == "A note."));
    assert!(p.lcd_note.is_none() && p.now.as_ref().is_some_and(|n| n.path == other && n.active));
    applog::stop();
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
