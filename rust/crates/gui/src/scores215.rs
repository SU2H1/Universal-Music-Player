//! 2.15 (issue #13 item 14) in the egui player (the tests; Rust app only), headlessly in a
//! 1024 x 768 window like the CI runners' screens: the fidelity score and the DSP score at the
//! top of Playback info's Output column.
//!
//! * Shared mode with nothing on: the system's mixer is the only point taken off; the volume
//!   below 100 % and the equalizer are named with theirs.
//! * The DSP score says 100 · Untouched with nothing on; with the equalizer on it is measured
//!   (Measuring… first) and names the tone and level changes; the DSP chain (Mono, in FFmpeg)
//!   adds the difference it leaves.
//! * Bit-perfect playback with nothing on scores 100 · Bit-perfect.
//! * In Japanese the rows, words and sentences are translated.

use egui::{pos2, vec2, Event, Rect};
use realhires::dspchain as d;
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::Player;

const W: f32 = 1024.0;
const H: f32 = 768.0;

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

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    v
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..5 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The text of the Output row `label` in Playback info, as drawn (the label's row: the text to
/// its right beside its middle, drawn after it in the window's layer).
fn row(texts: &[(String, Rect)], label: &str) -> String {
    let at = texts.iter().rposition(|(t, _)| t == label).unwrap_or_else(|| {
        panic!("{label:?} in Playback info: {:?}", texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>())
    });
    let l = texts[at].1;
    texts[at + 1..]
        .iter()
        .filter(|(_, r)| r.top() - 2.0 <= l.center().y && l.center().y <= r.bottom() + 2.0 && r.left() > l.right())
        .min_by(|a, b| a.1.left().total_cmp(&b.1.left()))
        .map(|(t, _)| t.clone())
        .unwrap_or_else(|| panic!("the value of {label:?}"))
}

/// Frames until the DSP score is measured (not "Measuring…").
fn measured(ctx: &egui::Context, p: &mut Player) -> String {
    run_until(ctx, p, "the DSP score", |p| !p.dsp_score.measuring() && p.dsp_score().is_some_and(|s| s.as_ref().err().map(String::as_str) != Some(realhires::fidelity::MEASURING)));
    row(&settle(ctx, p), i18n::tr("DSP score"))
}

#[test]
fn playback_info_scores_the_path_and_measures_the_processing_215() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-scores215-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    std::fs::create_dir_all(&music).unwrap();
    let song = realhires::paths::abspath(&music.join("01 Tone.flac").to_string_lossy());
    let args = ["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=44100:duration=120", "-sample_fmt", "s16", "-metadata", "title=Tone", &song];
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(args).status().unwrap().success());
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 1 && !p.library_updating());
    p.set_volume(1.0);
    p.play_list(vec![song.clone()], None, "Tone");
    run_until(&ctx, &mut p, "the song", |p| p.now.as_ref().is_some_and(|n| n.active) && p.engine.info().is_some_and(|o| o.facts.playing));
    p.open_info();
    let texts = settle(&ctx, &mut p);

    // ---- shared mode, nothing on: only the system's mixer
    let fidelity = row(&texts, "Fidelity");
    assert_eq!(fidelity, "90 · High quality\nThe system mixes the sound (shared mode) (−10)");
    assert_eq!(measured(&ctx, &mut p), "100 · Untouched", "nothing processes the sound");
    // the two rows are the first of the Output column
    let tops = ["Fidelity", "DSP score", "Device"].map(|l| texts.iter().rev().find(|(t, _)| t == l).map(|(_, r)| r.top()).unwrap_or(f32::NAN));
    assert!(tops[0] < tops[1] && tops[1] < tops[2], "Fidelity, DSP score, then Device: {tops:?}");

    // ---- the volume below 100 %
    p.set_volume(0.5);
    let fidelity = row(&settle(&ctx, &mut p), "Fidelity");
    assert_eq!(fidelity, "87 · High quality\nThe system mixes the sound (shared mode) (−10)\nThe volume is turned down to 50% (−3)");
    p.set_volume(1.0);

    // ---- the equalizer: taken off the fidelity score, and measured for the DSP score
    p.state.eq.enabled = true;
    p.state.eq.apply_preset("Bass Boost");
    p.set_eq();
    let texts = run(&ctx, &mut p, vec![]);
    assert_eq!(row(&texts, "DSP score"), "Measuring…", "measured in a thread of its own");
    let texts = settle(&ctx, &mut p);
    assert!(row(&texts, "Fidelity").ends_with("The equalizer is on (−10)"), "{}", row(&texts, "Fidelity"));
    let dsp = measured(&ctx, &mut p);
    let lines: Vec<&str> = dsp.lines().collect();
    assert!(lines[0].ends_with(" · Moderate") || lines[0].ends_with(" · Slight"), "{dsp}");
    assert!(lines[1].starts_with("The tone changes by up to ") && (lines[1].contains("around 63 Hz") || lines[1].contains("around 31.5 Hz")), "{dsp}");
    assert!(!dsp.contains("Compression"), "a filter changes nothing else: {dsp}");
    let eq_points: u32 = lines[0].split(' ').next().unwrap().parse().unwrap();
    assert!(eq_points < 90, "{dsp}");

    // ---- the DSP chain (Mono, in FFmpeg) after it: stereo changes leave a difference
    let mono = d::builtin().iter().find(|c| c.id == "builtin.mono").unwrap().clone();
    p.state.dsp.chain.push(d::new_entry(&mono));
    p.state.dsp.on = true;
    p.dsp_changed(false);
    let texts = settle(&ctx, &mut p);
    assert!(row(&texts, "Fidelity").contains("The DSP chain is on, with 1 effect (−10)"), "{}", row(&texts, "Fidelity"));
    let dsp = measured(&ctx, &mut p);
    assert!(dsp.contains("Compression, echo, stereo or other changes leave a difference at "), "{dsp}");
    let both: u32 = dsp.split(' ').next().unwrap().parse().unwrap();
    assert!(both < eq_points, "the chain takes more off: {dsp}");

    // ---- in Japanese
    i18n::set_thread_language("日本語");
    p.change_settings(|c| c.language = "日本語".into());
    i18n::set_thread_language("日本語");
    let texts = settle(&ctx, &mut p);
    let fidelity = row(&texts, i18n::tr("Fidelity"));
    let dsp = row(&texts, i18n::tr("DSP score"));
    assert_ne!(i18n::tr("Fidelity"), "Fidelity");
    for text in [&fidelity, &dsp] {
        for line in text.lines() {
            for english in ["The ", "changes", "Measuring", "Untouched", "Slight", "Moderate", "Heavy", "High quality", "Changed", "Bit-perfect"] {
                assert!(!line.contains(english), "translated: {line:?} in {text}");
            }
        }
    }
    i18n::set_thread_language("English");
    p.change_settings(|c| c.language = "English".into());
    i18n::set_thread_language("English");

    // ---- bit-perfect playback with nothing on: 100
    p.state.eq.enabled = false;
    p.set_eq();
    p.state.dsp.on = false;
    p.dsp_changed(false);
    p.change_settings(|c| c.bit_perfect = true);
    run_until(&ctx, &mut p, "bit-perfect playback", |p| p.engine.info().is_some_and(|o| o.facts.exclusive && o.facts.playing));
    let texts = settle(&ctx, &mut p);
    assert_eq!(row(&texts, "Fidelity"), "100 · Bit-perfect");
    assert_eq!(row(&texts, "DSP score"), "100 · Untouched");

    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
