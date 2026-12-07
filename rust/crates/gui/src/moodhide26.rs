//! 2.6 item 1aq in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: a card of the Moods page (a mood or a tempo) is
//! hidden from its right-click menu (the setting `hidden_moods`, saved at once), the page
//! then names the hidden cards with Show Them Again, which brings them back; no song is
//! removed; the Settings page's Library group lists the cards to hide; and Japanese.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

fn song(dir: &std::path::Path, n: usize) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{:02} Tune.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=5", 300 + 40 * n);
    let meta = [format!("title=Tune {n}"), "artist=Moody".to_string(), "album=Weather".to_string(), format!("track={}", n + 1)];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

fn isolate(tmp: &std::path::Path) {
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
    let mut texts = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
    out.drop_without_applying_deltas();
    texts
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn click_with(ctx: &egui::Context, p: &mut Player, at: Pos2, button: PointerButton) {
    let ev = |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Default::default() };
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![ev(true)]);
    run(ctx, p, vec![ev(false)]);
}

fn away(ctx: &egui::Context, p: &mut Player) {
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

fn find(texts: &[(String, Rect)], s: &str) -> Option<Rect> {
    texts.iter().find(|(t, _)| t == s).map(|(_, r)| *r)
}

fn cards(p: &Player) -> Vec<String> {
    p.moods.card_rects.iter().map(|c| c.0.clone()).collect()
}

/// Right-clicks a card and clicks `entry` in its menu.
fn card_menu(ctx: &egui::Context, p: &mut Player, card: &str, entry: &str) {
    let at = p.moods.card_rects.iter().find(|c| c.0 == card).unwrap_or_else(|| panic!("no {card} card: {:?}", cards(p))).1.center();
    click_with(ctx, p, at, PointerButton::Secondary);
    let texts = settle(ctx, p);
    let item = find(&texts, entry).unwrap_or_else(|| panic!("no {entry} in the menu: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()));
    click_with(ctx, p, item.center(), PointerButton::Primary);
    away(ctx, p);
}

#[test]
fn moods_26_hide_a_card_and_show_it_again() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-moodhide26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let paths: Vec<String> = (0..2).map(|n| song(&music, n)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == paths.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    p.go(Page::Moods);
    let texts = settle(&ctx, &mut p);
    assert_eq!(cards(&p), realhires::settings::MOOD_CARDS);
    assert!(find(&texts, "Show Them Again").is_none(), "nothing hidden yet");

    // ---- hide a mood and a tempo from their menus: gone from the page, saved, named
    card_menu(&ctx, &mut p, "Sad", "Hide from the Moods Page");
    card_menu(&ctx, &mut p, "Slow", "Hide from the Moods Page");
    let texts = settle(&ctx, &mut p);
    assert_eq!(cards(&p), ["Happy", "Chill", "Intense", "Up-tempo", "Mid-tempo"]);
    assert_eq!(p.scanner.cfg.hidden_moods, ["Sad", "Slow"]);
    assert_eq!(realhires::settings::load(None).hidden_moods, ["Sad", "Slow"], "saved at once");
    assert!(find(&texts, "Hidden: Sad, Slow").is_some(), "{:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert_eq!(p.lib.tracks.len(), paths.len(), "no song removed");
    assert!(paths.iter().all(|x| std::path::Path::new(x).is_file()));
    // a hidden card's page still opens from elsewhere (a link or a tab): nothing is lost
    p.go(Page::Mood("mood", "Sad".into()));
    let texts = settle(&ctx, &mut p);
    assert!(find(&texts, "Sad").is_some());
    p.go(Page::Moods);
    settle(&ctx, &mut p);

    // ---- the Settings page's Library group lists the cards to hide, ticked as they are
    let info = Settings::field_info().into_iter().find(|f| f.name == "hidden_moods").unwrap();
    assert_eq!(info.group, "Library");

    // ---- Show Them Again brings every card back
    let texts = settle(&ctx, &mut p);
    let again = find(&texts, "Show Them Again").expect("Show Them Again");
    click_with(&ctx, &mut p, again.center(), PointerButton::Primary);
    away(&ctx, &mut p);
    let texts = settle(&ctx, &mut p);
    assert_eq!(cards(&p), realhires::settings::MOOD_CARDS);
    assert!(p.scanner.cfg.hidden_moods.is_empty() && realhires::settings::load(None).hidden_moods.is_empty());
    assert!(find(&texts, "Show Them Again").is_none());

    // ---- Japanese
    i18n::set_thread_language("日本語");
    settle(&ctx, &mut p);
    let at = p.moods.card_rects.iter().find(|c| c.0 == "Happy").unwrap().1.center();
    click_with(&ctx, &mut p, at, PointerButton::Secondary);
    let texts = settle(&ctx, &mut p);
    let item = find(&texts, "「ムード」ページで非表示にする").expect("the menu in Japanese");
    click_with(&ctx, &mut p, item.center(), PointerButton::Primary);
    away(&ctx, &mut p);
    let texts = settle(&ctx, &mut p);
    assert_eq!(p.scanner.cfg.hidden_moods, ["Happy"]);
    let happy = i18n::tr("Happy").to_string();
    assert!(find(&texts, &format!("非表示：{happy}")).is_some() && find(&texts, "再表示する").is_some());
    i18n::set_thread_language("en");

    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
