//! 2.22 (issue #13 item 20): the yearly recap (`recapwin.rs`; the tests, Rust app only),
//! headlessly in a 1024 x 768 window like the CI runners' screens: the recaps of past years
//! with plays are made at once and only the newest pops up; the card shows the year's minutes,
//! streak, top lists and highlights; its colours and sections can be changed and are kept,
//! its numbers not; another year can be picked; Save as Image… writes the card as a PNG;
//! Esc closes it, and it never pops up again; Your Stats' Yearly Recap… opens it again, and is
//! greyed out before the first recap.

use std::path::Path;
use std::sync::Arc;

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{musiclib, playerstate, recap, stats};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// (title, artist, album)
const SONGS: [(&str, &str, &str); 3] = [("Apple Pie", "Ann Archer", "Autumn"), ("Blue Moon", "Ben Brook", "Breeze"), ("Dry Leaf", "Cara Cole", "Cliff")];

type Texts = Vec<(String, Rect)>;

fn song(dir: &Path, n: usize, (title, artist, album): (&str, &str, &str)) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=20", 300 + 40 * n);
    let meta = [format!("title={title}"), format!("artist={artist}"), format!("album={album}"), "genre=Jazz".to_string()];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

fn isolate(tmp: &Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
    std::env::set_var("REALHIRES_NO_ANIMATION", "1");
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(recap::RECAPS_ENV, tmp.join("recaps.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
}

/// A frame: the texts drawn and the viewport commands given (a screenshot asked for).
fn frame(ctx: &egui::Context, p: &mut Player, clock: &mut f64, events: Vec<Event>) -> (Texts, Vec<egui::ViewportCommand>) {
    fn walk(shape: &egui::Shape, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    *clock += 0.25;
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), time: Some(*clock), events, ..Default::default() };
    let mut output = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut out = vec![];
    output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
    let commands = output.viewport_output.get_mut(&egui::ViewportId::ROOT).map(|v| std::mem::take(&mut v.commands)).unwrap_or_default();
    output.drop_without_applying_deltas();
    (out, commands)
}

fn run(ctx: &egui::Context, p: &mut Player, clock: &mut f64, events: Vec<Event>) -> Texts {
    frame(ctx, p, clock, events).0
}

fn settle(ctx: &egui::Context, p: &mut Player, clock: &mut f64) -> Texts {
    for _ in 0..4 {
        run(ctx, p, clock, vec![]);
    }
    run(ctx, p, clock, vec![])
}

/// A click at `at` (the press and its release in later frames, as egui wants them).
fn click(ctx: &egui::Context, p: &mut Player, clock: &mut f64, at: Pos2) -> Texts {
    run(ctx, p, clock, vec![Event::PointerMoved(at)]);
    let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
    run(ctx, p, clock, vec![press(true)]);
    run(ctx, p, clock, vec![press(false)]);
    settle(ctx, p, clock)
}

fn key(ctx: &egui::Context, p: &mut Player, clock: &mut f64, k: egui::Key) -> Texts {
    let ev = |pressed| Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
    run(ctx, p, clock, vec![ev(true)]);
    run(ctx, p, clock, vec![ev(false)]);
    settle(ctx, p, clock)
}

fn find(t: &Texts, text: &str) -> Rect {
    t.iter().find(|(s, _)| s == text).map(|(_, r)| *r).unwrap_or_else(|| panic!("{text:?} is not shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>()))
}

fn shows(t: &Texts, text: &str) -> bool {
    t.iter().any(|(s, _)| s == text)
}

/// The Unix time of noon on a day of `year`.
fn noon(year: i32, month: u32, day: u32) -> f64 {
    stats::local_midnight(year, month, day) + 43200.0
}

#[test]
fn yearly_recap_222() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-recap222-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let files: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let mut clock = 0.0;
    let t0 = std::time::Instant::now();
    while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
        assert!(t0.elapsed() < std::time::Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, &mut clock, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    // ---- before any recap: Your Stats' button is there, greyed out, and nothing pops up
    p.recaps.in_tests = true;
    p.go(Page::Stats);
    let t = settle(&ctx, &mut p, &mut clock);
    assert!(shows(&t, "Yearly Recap…"), "Your Stats has the button");
    assert!(p.recap_win.is_none() && p.recaps.list.is_empty());
    let t = click(&ctx, &mut p, &mut clock, find(&t, "Yearly Recap…").center());
    assert!(p.recap_win.is_none(), "greyed out: no recap yet");
    assert!(!shows(&t, "Yearly Recap"));

    // ---- plays two and one years ago (both recaps are out, whatever today is)
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    let year = stats::local_parts(now).year - 1;
    let [apple, blue, dry] = [0, 1, 2].map(|i| p.lib.track(&files[i]).unwrap().clone());
    let h = p.history.as_ref().unwrap();
    // last year: Apple Pie on 3 to 6 March (a 4-day streak) and 5 times on 10 June, Blue Moon
    // twice in June; a play after 1 December belongs to no recap; the year before: Dry Leaf once
    for d in 3..=6 {
        assert!(h.add_play(&apple, noon(year, 3, d), apple.duration));
    }
    for k in 0..5 {
        assert!(h.add_play(&apple, noon(year, 6, 10) + k as f64 * 60.0, apple.duration));
    }
    for d in [11, 12] {
        assert!(h.add_play(&blue, noon(year, 6, d), blue.duration));
    }
    assert!(h.add_play(&dry, noon(year, 12, 20), dry.duration));
    assert!(h.add_play(&dry, noon(year - 1, 5, 1), dry.duration));
    p.history_gen += 1;
    // the hourly look comes again (as at the next start)
    p.recaps = crate::recapwin::Recaps::testing();
    p.go(Page::Library);
    let t = settle(&ctx, &mut p, &mut clock);
    let years: Vec<i32> = p.recaps.list.iter().map(|r| r.year).collect();
    assert_eq!(years, [year - 1, year], "every past year with plays, oldest first");
    assert!(p.recaps.list.iter().all(|r| r.seen), "the older one made as seen, the newer one shown");
    assert_eq!(p.recap_win.as_ref().map(|w| w.year), Some(year), "only the newest pops up");
    let r = p.recaps.list[1].clone();
    assert_eq!((r.plays, r.streak, r.days, r.top_month), (11, 4, 7, 6));
    assert_eq!(r.top_songs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Apple Pie", "Blue Moon"], "Dry Leaf of 20 December is in no list");
    let saved = recap::load(None);
    assert_eq!(saved, p.recaps.list, "kept in recaps.json");
    assert!(tmp.join("recaps.json").is_file());

    // ---- the card
    assert!(shows(&t, "Yearly Recap"), "the window's title");
    let title = format!("Your {year} in music");
    let card = p.recap_win.as_ref().unwrap().card.expect("the card is drawn");
    assert!(card.height() > 500.0 && (card.width() / card.height() - 9.0 / 16.0).abs() < 0.01, "a 9:16 card as large as fits: {card:?}");
    assert!(card.max.y <= H && card.max.x <= W, "on the screen: {card:?}");
    for text in [title.as_str(), "MINUTES LISTENED", "LONGEST LISTENING STREAK", "4 days in a row", "TOP SONGS", "1. Apple Pie · Ann Archer", "2. Blue Moon · Ben Brook", "TOP ARTISTS", "1. Ann Archer", "TOP ALBUMS", "TOP GENRES", "1. Jazz", "HIGHLIGHTS", "June", realhires::APP_NAME] {
        find(&t, text);
        assert!(t.iter().any(|(s, at)| s == text && card.contains(at.center())), "{text:?} is on the card {card:?}");
    }
    for text in ["Colours", "Background", "Accent", "Sections", "Top songs", "Save as Image…"] {
        let at = find(&t, text);
        assert!(!card.contains(at.center()) && at.max.y <= H, "{text:?} beside the card");
    }
    assert!(!shows(&t, "Reset Colours"), "the colours are the default ones");

    // ---- a section left out: off the card, kept; the numbers stay
    let t = click(&ctx, &mut p, &mut clock, find(&t, "Top songs").center());
    assert!(!shows(&t, "TOP SONGS") && !shows(&t, "1. Apple Pie · Ann Archer"), "Top songs is left out");
    assert!(shows(&t, "TOP ARTISTS") && shows(&t, "MINUTES LISTENED"));
    assert_eq!(recap::load(None)[1].hidden, ["songs"], "kept");
    assert_eq!(recap::load(None)[1].top_songs, r.top_songs, "its numbers are kept");
    // ---- the colours: changed ones can be reset (the picker is egui's own)
    p.recaps.list[1].look.background = "#000000".into();
    let t = settle(&ctx, &mut p, &mut clock);
    let t = click(&ctx, &mut p, &mut clock, find(&t, "Reset Colours").center());
    assert_eq!(p.recaps.list[1].look, recap::Look::default());
    assert_eq!(recap::load(None)[1].look, recap::Look::default(), "kept");
    assert!(!shows(&t, "Reset Colours"));

    // ---- another year
    p.recap_win.as_mut().unwrap().year = year - 1;
    let t = settle(&ctx, &mut p, &mut clock);
    assert!(shows(&t, &format!("Your {} in music", year - 1)) && shows(&t, "1. Dry Leaf · Cara Cole"), "the year before");
    assert!(shows(&t, &(year - 1).to_string()), "the year's list");
    p.recap_win.as_mut().unwrap().year = year;
    settle(&ctx, &mut p, &mut clock);

    // ---- Save as Image…: a screenshot of the window, cut to the card
    let png = tmp.join("My recap.png");
    p.recap_win.as_mut().unwrap().save_picture_to(&ctx, &png);
    let mut shot = None;
    for _ in 0..4 {
        let (_, commands) = frame(&ctx, &mut p, &mut clock, vec![]);
        if let Some(cb) = commands.into_iter().find_map(|c| if let egui::ViewportCommand::Screenshot(cb) = c { Some(cb) } else { None }) {
            shot = Some(cb);
            break;
        }
    }
    let shot = shot.expect("a screenshot is asked for");
    let ppp = ctx.pixels_per_point();
    let size = [(W * ppp) as usize, (H * ppp) as usize];
    let card = p.recap_win.as_ref().unwrap().card.unwrap();
    // the card's pixels red, the rest blue
    let pixels = (0..size[0] * size[1])
        .map(|i| {
            let (x, y) = ((i % size[0]) as f32 / ppp, (i / size[0]) as f32 / ppp);
            if card.contains(pos2(x + 0.5, y + 0.5)) { egui::Color32::RED } else { egui::Color32::BLUE }
        })
        .collect();
    shot.complete(Arc::new(egui::ColorImage { size, pixels, source_size: vec2(size[0] as f32, size[1] as f32) }));
    let t = settle(&ctx, &mut p, &mut clock);
    assert!(shows(&t, "Saved as My recap.png."), "{:?}", p.recap_win.as_ref().unwrap().saved);
    let img = image::open(&png).expect("a PNG").to_rgba8();
    assert_eq!((img.width() as f32, img.height() as f32), ((card.width() * ppp).round(), (card.height() * ppp).round()), "the card's size");
    assert!(img.pixels().all(|px| px.0 == [255, 0, 0, 255]), "only the card");
    assert!(!tmp.join("My recap.png.tmp").exists());

    // ---- Esc closes it; it never pops up again, also after a restart
    key(&ctx, &mut p, &mut clock, egui::Key::Escape);
    assert!(p.recap_win.is_none(), "Esc closes it");
    p.recaps = crate::recapwin::Recaps::testing();
    let t = settle(&ctx, &mut p, &mut clock);
    assert!(p.recap_win.is_none() && !shows(&t, &title), "seen: no pop-up");
    assert_eq!(p.recaps.list.len(), 2, "loaded, nothing made twice");

    // ---- Your Stats' Yearly Recap… opens the newest again
    p.go(Page::Stats);
    let t = settle(&ctx, &mut p, &mut clock);
    let t = click(&ctx, &mut p, &mut clock, find(&t, "Yearly Recap…").center());
    assert_eq!(p.recap_win.as_ref().map(|w| w.year), Some(year));
    assert!(shows(&t, &title) && !shows(&t, "TOP SONGS"), "as it was left");

    // ---- in Japanese too
    realhires::i18n::set_thread_language("ja");
    let t = settle(&ctx, &mut p, &mut clock);
    assert!(!shows(&t, &title) && !shows(&t, "Sections"), "translated");
    realhires::i18n::set_thread_language("en");
    std::env::remove_var(recap::RECAPS_ENV);
    let _ = std::fs::remove_dir_all(&tmp);
}
