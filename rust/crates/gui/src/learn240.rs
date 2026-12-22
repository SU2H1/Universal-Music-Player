//! 2.40 in the egui player (the user's choice of 2026-12-22, "Build both"), headlessly: the
//! songs of New For You that stay on the screen are written down as seen today, once, and count
//! from tomorrow; scrolling past or looking at the Favourites Mix writes nothing; and what
//! matters to the listener is learned from the plays before today and forgotten with them.

use std::time::{Duration, Instant};

use realhires::learn::{Strengths, GENRE};
use realhires::settings::Settings;

use crate::player::{Page, Player};
use crate::shuffle239::{frame, is_jazz, isolate, make_songs, start, SONGS};

const DAY: f64 = 86_400.0;

/// Frames for `seconds`.
fn look(ctx: &egui::Context, p: &mut Player, seconds: f64) {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs_f64(seconds) {
        frame(ctx, p);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn suggestions_seen_and_strengths_learned_240() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-learn240-{}", std::process::id()));
    isolate(&tmp);
    let paths = make_songs(&tmp.join("Music"));
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = start(&ctx, &cfg);
    let now = crate::foryou::now();
    assert_eq!(*p.strengths(now), Strengths::default(), "nothing played yet");

    // ---- thirty days of the first twenty songs: the jazz heard, the techno skipped
    let first: Vec<_> = paths[..20].iter().map(|x| p.lib.track(x).unwrap().clone()).collect();
    for d in (2..32).rev() {
        for i in 0..8 {
            let n = (d * 7 + i * 3) % 20;
            let started = now - d as f64 * DAY + i as f64 * 40.0;
            assert!(p.history.as_ref().unwrap().add_play(&first[n], started, if is_jazz(n) { 30.0 } else { 2.0 }));
        }
    }
    p.history_gen += 1;
    assert_eq!(*p.strengths(now), Strengths::default(), "learned once a day");
    p.learned.forget();
    let s = p.strengths(now);
    assert_ne!(*s, Strengths::default());
    assert!(s.taste[GENRE] > 0.0, "{s:?}");

    // ---- New For You: jazz not played yet; its rows on the screen count once, from tomorrow
    let mix = p.mix_songs("discover");
    assert!(mix.len() >= 5 && mix.iter().all(|x| paths[20..].contains(x)), "{mix:?}");
    let seen = |p: &Player, days: f64| p.history.as_ref().unwrap().ignored(now + days * DAY);
    p.go(Page::Mix("favourites".into()));
    look(&ctx, &mut p, 2.6);
    p.go(Page::Mix("discover".into()));
    look(&ctx, &mut p, 0.4);
    p.go(Page::ForYou);
    look(&ctx, &mut p, 0.1);
    assert!(seen(&p, 1.0).is_empty(), "favourites, or only a glance");
    p.go(Page::Mix("discover".into()));
    let t0 = Instant::now();
    while seen(&p, 1.0).is_empty() {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for the songs to count as seen");
        look(&ctx, &mut p, 0.2);
    }
    look(&ctx, &mut p, 0.3);
    let rows = p.rows_on_screen.clone();
    assert!(rows.start == 0 && rows.end >= 3 && rows.end <= mix.len() && mix.len() <= SONGS, "{rows:?}");
    let shown = seen(&p, 1.0);
    assert_eq!(shown.len(), rows.len());
    assert!(mix[rows].iter().all(|x| shown[x] == 1), "{shown:?}");
    assert!(seen(&p, 0.0).is_empty(), "the mix stays as it is today");

    // ---- the history cleared: nothing is known any more
    p.clear_history();
    assert_eq!(*p.strengths(now), Strengths::default());
    assert!(seen(&p, 1.0).is_empty());
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
