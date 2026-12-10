//! 2.20 (issue #13 item 17): "Easy customisation" (`customize.rs`; the tests, Rust app only),
//! headlessly in a 1024 x 768 window like the CI runners' screens: the Text size setting
//! zooms the whole app; Settings → Appearance shows the Customize section, whose colours
//! make "My colours" from a built-in theme (the built-in theme stays as it was) and then
//! change it, change the user's own theme in use directly, and make "My colours 2" from
//! another built-in theme; its panel choices (clicked on the page) and the sidebar width go
//! into the layout and player.json.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::json::Value;
use realhires::settings::Settings;
use realhires::{i18n, layout, musiclib, playerstate, themes};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

type Texts = Vec<(String, Rect)>;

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

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Texts {
    fn walk(shape: &egui::Shape, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let output = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut out = vec![];
    output.shapes.iter().for_each(|s| walk(&s.shape, &mut out));
    output.drop_without_applying_deltas();
    out
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Texts {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    run(ctx, p, vec![Event::PointerMoved(pos2(W / 2.0, 6.0))]);
    settle(ctx, p);
}

/// Scroll the Settings page until `text` (after `after`, the section's heading) is in view.
fn scroll_to(ctx: &egui::Context, p: &mut Player, after: &str, text: &str) -> Rect {
    for _ in 0..40 {
        let texts = settle(ctx, p);
        let start = texts.iter().position(|(t, _)| t == after);
        let found = start.and_then(|s| texts[s..].iter().find(|(t, _)| t == text).map(|(_, r)| *r));
        if let Some(r) = found.filter(|r| r.bottom() < H - 120.0 && r.top() > 60.0) {
            return r;
        }
        run(ctx, p, vec![Event::PointerMoved(pos2(600.0, 400.0))]);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        };
        run(ctx, p, vec![wheel]);
        for _ in 0..20 {
            run(ctx, p, vec![]);
        }
    }
    panic!("{text:?} after {after:?} never showed on the Settings page");
}

#[test]
fn customize_text_size_colours_and_panels_220() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-customize220-{}", std::process::id()));
    isolate(&tmp);
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    settle(&ctx, &mut p);

    // ---- Text size: the whole app is zoomed, and back
    assert_eq!(ctx.zoom_factor(), 1.0);
    p.change_settings(|c| c.text_size = 120);
    settle(&ctx, &mut p);
    assert!((ctx.zoom_factor() - 1.2).abs() < 1e-6, "{}", ctx.zoom_factor());
    p.change_settings(|c| c.text_size = 500);
    settle(&ctx, &mut p);
    assert!((ctx.zoom_factor() - 1.3).abs() < 1e-6, "kept within 80–130 %: {}", ctx.zoom_factor());
    p.change_settings(|c| c.text_size = 100);
    settle(&ctx, &mut p);
    assert_eq!(ctx.zoom_factor(), 1.0);

    // ---- the section is on Settings → Appearance, with its colours and panels
    p.settings_group = realhires::settings::GROUPS.iter().position(|g| *g == "Appearance").unwrap();
    p.go(Page::Settings);
    settle(&ctx, &mut p);
    scroll_to(&ctx, &mut p, "Customize", "Sidebar width");
    let texts = settle(&ctx, &mut p);
    let at = texts.iter().position(|(t, _)| t == "Customize").expect("the Customize section");
    for t in ["Sidebar", "Page", "Playback bar", "Accent", "Text", "Now Playing cover", "Sidebar width"] {
        assert!(texts[at..].iter().any(|(x, _)| x == t), "{t} in Customize");
    }

    // ---- a colour of a built-in theme: "My colours" is made from it and used
    let light = themes::builtin("Light").unwrap();
    assert_eq!(p.customize_color("sidebar", "#112233").as_deref(), Some("My colours"));
    assert_eq!(p.scanner.cfg.theme, "My colours");
    assert_eq!(p.custom_themes.len(), 1);
    let mine = &p.custom_themes[0];
    assert_eq!(mine.colors[1], "#112233");
    assert_eq!(mine.dark, light.dark);
    for k in [0, 2, 3, 4, 5, 6, 7] {
        assert_eq!(mine.colors[k], light.colors[k], "{} is the Light theme's", themes::COLOR_KEYS[k]);
    }
    assert_eq!(themes::builtin("Light").unwrap(), light, "the built-in theme stays as it was");
    // ---- then that theme is changed (no second copy), and kept in themes.json
    assert_eq!(p.customize_color("accent", "#ff0000").as_deref(), Some("My colours"));
    assert_eq!(p.custom_themes.len(), 1);
    let saved = themes::load_custom(None);
    assert_eq!(saved.len(), 1);
    assert_eq!((saved[0].colors[1].as_str(), saved[0].colors[5].as_str()), ("#112233", "#ff0000"));
    settle(&ctx, &mut p);
    assert_eq!(crate::look::current(&ctx).accent, crate::look::parse_hex("#ff0000"), "drawn with it at once");
    // ---- another built-in theme: "My colours 2"
    p.set_theme("Dark");
    assert_eq!(p.customize_color("text", "#eeeeee").as_deref(), Some("My colours 2"));
    assert!(p.custom_themes[1].dark, "a copy of the Dark theme");
    assert_eq!(p.custom_themes.len(), 2);
    assert_eq!(p.customize_color("nothing", "#000000"), None);
    p.set_theme("Light");

    // ---- the panels, clicked on the page: kept in the layout and player.json
    assert_eq!(p.state.layout.bar, "top");
    let bottom = scroll_to(&ctx, &mut p, "Customize", "At the bottom");
    click(&ctx, &mut p, bottom.left_center() - vec2(10.0, 0.0));
    assert_eq!(p.state.layout.bar, "bottom", "the playback bar moved to the bottom");
    let right = scroll_to(&ctx, &mut p, "Customize", "On the right");
    click(&ctx, &mut p, right.left_center() - vec2(10.0, 0.0));
    assert_eq!(p.state.layout.sidebar_side, "right");
    p.change_layout("sidebar_width", Value::Int(300));
    let kept = playerstate::load(None).layout;
    assert_eq!((kept.bar.as_str(), kept.sidebar_side.as_str(), kept.sidebar_width), ("bottom", "right", 300));
    assert_eq!(layout::Layout::default().sidebar_width, layout::SIDEBAR_WIDTH);
    let _ = std::fs::remove_dir_all(&tmp);
}
