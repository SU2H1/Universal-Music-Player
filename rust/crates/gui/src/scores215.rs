//! 2.15 (issue #13 item 14) in the egui player (the tests; Rust app only), headlessly in a
//! 1024 x 768 window like the CI runners' screens: the fidelity score and the DSP score at the
//! top of Playback info's Output column.
//!
//! * Shared mode with nothing on: the system's mixer is the only point taken off; the volume
//!   below 100 % and the equalizer are named with theirs.
//! * The DSP score says 100 · Untouched with nothing on; with the equalizer on it is measured
//!   (Measuring… first) and names the tone and level changes; the DSP chain (Mono, in FFmpeg)
//!   adds the difference it leaves.
//! * 2.28: once measured, the fidelity score takes the equalizer and the chain off by how much
//!   they change the sound (a gentler equalizer takes less off); the scores are cards side by
//!   side under the song and its signal path.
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

/// Whether `text` is drawn.
fn shown(texts: &[(String, Rect)], text: &str) -> bool {
    texts.iter().any(|(t, _)| t == text)
}

/// Where `text` was drawn last.
fn at(texts: &[(String, Rect)], text: &str) -> Rect {
    texts.iter().rev().find(|(t, _)| t == text).map(|(_, r)| *r).unwrap_or_else(|| {
        panic!("{text:?} in Playback info: {:?}", texts.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>())
    })
}

/// 2.28: a score as its card draws it: the points, the word, and every line's sentence with
/// its points apart.
fn card_shows(texts: &[(String, Rect)], score: &str) {
    let mut lines = score.lines();
    let head = lines.next().unwrap();
    let (points, word) = head.split_once(" · ").unwrap_or((head, ""));
    if !word.is_empty() {
        assert!(shown(texts, points) && shown(texts, word), "{head:?} on its card");
    }
    for line in lines {
        let (text, off) = crate::infowin::split_points(line);
        assert!(shown(texts, &text) && shown(texts, &off), "{line:?} on its card");
    }
}

/// Frames until the DSP score is measured (not "Measuring…").
fn measured(ctx: &egui::Context, p: &mut Player) -> String {
    settle(ctx, p); // (the window asks the engine what processes the sound, a frame later)
    run_until(ctx, p, "the DSP score", |p| !p.dsp_score.measuring() && p.dsp_score().is_some_and(|s| s.as_ref().err().map(String::as_str) != Some(realhires::fidelity::MEASURING)));
    let texts = settle(ctx, p);
    let dsp = p.dsp_score_text();
    card_shows(&texts, &dsp);
    dsp
}

/// The fidelity score now, checked against its card.
fn fidelity(ctx: &egui::Context, p: &mut Player) -> String {
    let texts = settle(ctx, p);
    let text = p.fidelity_text_now();
    card_shows(&texts, &text);
    text
}

/// The points of a score's first line ("87 · High quality").
fn points(score: &str) -> u32 {
    score.split(' ').next().unwrap().parse().unwrap_or_else(|_| panic!("no points in {score:?}"))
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
    assert_eq!(fidelity(&ctx, &mut p), "90 · High quality\nThe system mixes the sound (shared mode) (−10)");
    assert_eq!(measured(&ctx, &mut p), "100 · Untouched", "nothing processes the sound");
    // 2.28: the two cards at the top of the left column, the Output section's controls at the
    // top of the right one, the song and the signal path above them
    let (fid, dsp, device) = (at(&texts, "Fidelity"), at(&texts, "DSP score"), at(&texts, "Device"));
    assert!(fid.bottom() < dsp.top() && (fid.left() - dsp.left()).abs() < 2.0, "one above the other: {fid:?} {dsp:?}");
    assert!(fid.right() < device.left() && device.top() - fid.top() < 80.0, "beside the Output section: {fid:?} {device:?}");
    for text in ["Tone", "Signal path", "File", "Equalizer", "DSP chain", "Volume", "Resampling", "100%"] {
        assert!(shown(&texts, text), "{text:?} at the top of Playback info");
    }
    assert!(at(&texts, "Signal path").bottom() < fid.top());
    assert!(texts.iter().any(|(t, _)| t.ends_with("Shared mode")), "the device's tile says how it is used");

    // ---- the volume below 100 %
    p.set_volume(0.5);
    assert_eq!(fidelity(&ctx, &mut p), "87 · High quality\nThe system mixes the sound (shared mode) (−10)\nThe volume is turned down to 50% (−3)");
    assert!(shown(&settle(&ctx, &mut p), "50%"), "the Volume tile");
    p.set_volume(1.0);

    // ---- the equalizer: measured for the DSP score, and (2.28) taken off the fidelity score by
    // how much it changes the sound once measured (10 while it is measured)
    p.state.eq.enabled = true;
    p.state.eq.apply_preset("Bass Boost");
    p.set_eq();
    run(&ctx, &mut p, vec![]);
    assert_eq!(p.dsp_score_text(), "Measuring…", "measured in a thread of its own");
    assert!(p.fidelity_text_now().ends_with("The equalizer is on (−10)"), "{}", p.fidelity_text_now());
    let dsp = measured(&ctx, &mut p);
    let lines: Vec<&str> = dsp.lines().collect();
    assert!(lines[0].ends_with(" · Moderate") || lines[0].ends_with(" · Slight"), "{dsp}");
    assert!(lines[1].starts_with("The tone changes by up to ") && (lines[1].contains("around 63 Hz") || lines[1].contains("around 31.5 Hz")), "{dsp}");
    assert!(!dsp.contains("Compression"), "a filter changes nothing else: {dsp}");
    let eq_points = points(&dsp);
    assert!(eq_points < 90, "{dsp}");
    let strong = fidelity(&ctx, &mut p);
    let taken = realhires::fidelity::processing_points(&realhires::fidelity::Score { points: eq_points, word: "", lines: vec![] });
    assert!(
        strong.ends_with(&format!("The sound is changed by the equalizer: their DSP score is {eq_points} (−{taken})")),
        "{strong}"
    );
    assert_eq!(points(&strong), 90 - taken);
    // a gentler equalizer takes less off (the user: "changing EQ doesn't change Fidelity score")
    for g in p.state.eq.gains.iter_mut() {
        *g /= 4.0;
    }
    p.set_eq();
    let gentle_dsp = measured(&ctx, &mut p);
    let gentle = fidelity(&ctx, &mut p);
    assert!(points(&gentle_dsp) > eq_points, "{gentle_dsp} after {dsp}");
    assert!(points(&gentle) > points(&strong), "{gentle} after {strong}");
    assert!(shown(&settle(&ctx, &mut p), "On"), "the Equalizer tile");

    // ---- the DSP chain (Mono, in FFmpeg) after it: stereo changes leave a difference
    let mono = d::builtin().iter().find(|c| c.id == "builtin.mono").unwrap().clone();
    p.state.dsp.chain.push(d::new_entry(&mono));
    p.state.dsp.on = true;
    p.dsp_changed(false);
    run(&ctx, &mut p, vec![]);
    assert!(p.fidelity_text_now().contains("The DSP chain is on, with 1 effect (−10)"), "while measured: {}", p.fidelity_text_now());
    let dsp = measured(&ctx, &mut p);
    assert!(dsp.contains("Compression, echo, stereo or other changes leave a difference at "), "{dsp}");
    assert!(points(&dsp) < points(&gentle_dsp), "the chain takes more off: {dsp}");
    let both = fidelity(&ctx, &mut p);
    assert!(both.contains("The sound is changed by the equalizer and the DSP chain: their DSP score is "), "{both}");
    assert!(points(&both) < points(&gentle), "{both}");
    assert!(shown(&settle(&ctx, &mut p), "1 effect"), "the DSP chain tile");

    // ---- in Japanese
    i18n::set_thread_language("日本語");
    p.change_settings(|c| c.language = "日本語".into());
    i18n::set_thread_language("日本語");
    let texts = settle(&ctx, &mut p);
    assert_ne!(i18n::tr("Fidelity"), "Fidelity");
    assert!(shown(&texts, i18n::tr("Fidelity")) && shown(&texts, i18n::tr("DSP score")) && shown(&texts, i18n::tr("Signal path")));
    let fid = fidelity(&ctx, &mut p);
    let dsp = measured(&ctx, &mut p);
    for text in [&fid, &dsp] {
        for line in text.lines() {
            for english in ["The ", "changes", "sound", "Measuring", "Untouched", "Slight", "Moderate", "Heavy", "High quality", "Changed", "Bit-perfect"] {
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
    assert_eq!(fidelity(&ctx, &mut p), "100 · Bit-perfect");
    assert_eq!(p.dsp_score_text(), "100 · Untouched");
    let texts = settle(&ctx, &mut p);
    assert!(shown(&texts, "Nothing is taken off."));
    assert!(texts.iter().any(|(t, _)| t.ends_with("Exclusive mode")), "the device's tile");

    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
