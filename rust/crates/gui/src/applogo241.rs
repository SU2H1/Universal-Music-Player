//! 2.41: the user's own app logo (`applogo.rs`; the test, Rust app only), headlessly in a
//! 1024 x 768 window like the CI runners' screens: Settings → Appearance → App logo takes a
//! wide picture whole with transparent edges, the window's icon is that picture from then on
//! and after a restart, a file that is no picture changes nothing and says so, another profile
//! keeps the logo, and Use the Original Logo goes back.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};

use crate::applogo;
use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<String> {
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let output = ctx.run_ui(raw, |ui| p.ui(ui));
    let texts = output.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_string()) } else { None }).collect();
    output.drop_without_applying_deltas();
    texts
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<String> {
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
    settle(ctx, p);
}

/// Scroll until the button `key` of App logo is in view.
fn button(ctx: &egui::Context, p: &mut Player, key: &str) -> Pos2 {
    for _ in 0..60 {
        settle(ctx, p);
        let r = p.logo.hits.iter().find(|(k, _)| *k == key).map(|(_, r)| *r);
        if let Some(r) = r.filter(|r| r.bottom() < H - 120.0 && r.top() > 90.0) {
            return r.center();
        }
        let up = r.is_some_and(|r| r.top() <= 90.0);
        run(ctx, p, vec![Event::PointerMoved(pos2(600.0, 400.0))]);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, if up { 120.0 } else { -120.0 }),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        };
        run(ctx, p, vec![wheel]);
        for _ in 0..20 {
            run(ctx, p, vec![]);
        }
    }
    panic!("{key} never showed on the Settings page");
}

/// The window icon's pixel at (x, y).
fn at(x: usize, y: usize) -> [u8; 4] {
    let i = applogo::icon().unwrap();
    assert_eq!((i.width, i.height), (applogo::PX, applogo::PX));
    i.rgba[(y * i.width as usize + x) * 4..][..4].try_into().unwrap()
}

#[test]
fn own_app_logo_241() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-logo241-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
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
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();

    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg.clone(), vec![]);
    p.go(Page::Settings);
    p.settings_group = crate::pages::settings_tab_of("Appearance");
    let original = applogo::icon().unwrap();
    button(&ctx, &mut p, "choose");
    assert!(!p.logo.own);

    // ---- a file that is no picture changes nothing and says so
    let bad = tmp.join("notes.png");
    std::fs::write(&bad, "no picture").unwrap();
    p.choose_logo(&bad);
    let texts = settle(&ctx, &mut p);
    assert!(texts.iter().any(|t| t == applogo::UNREADABLE), "{texts:?}");
    assert!(!applogo::file().exists());

    // ---- a wide picture, with a name in Japanese: whole, with transparent edges
    let wide = tmp.join("ロゴ.png");
    image::RgbaImage::from_pixel(200, 100, image::Rgba([10, 200, 30, 255])).save(&wide).unwrap();
    p.choose_logo(&wide);
    let texts = settle(&ctx, &mut p);
    assert!(p.logo.own && !texts.iter().any(|t| t == applogo::UNREADABLE));
    assert_eq!(at(256, 20)[3], 0, "nothing above it");
    let [r, g, b, a] = at(256, 256);
    assert!(a == 255 && r < 30 && g > 180 && b < 50, "{:?}", [r, g, b, a]);
    assert_eq!(at(2, 256)[3], 255, "as wide as the logo");
    assert!(wide.exists(), "the file chosen is only read");

    // ---- after a restart, and for every profile (they share player.json's folder)
    drop(p);
    let mut p = Player::new(&ctx, cfg, vec![]);
    p.go(Page::Settings);
    p.settings_group = crate::pages::settings_tab_of("Appearance");
    let back = button(&ctx, &mut p, "original");
    assert!(p.logo.own && at(256, 256)[1] > 180);

    // ---- and the original again, with a click
    click(&ctx, &mut p, back);
    assert!(!p.logo.own && !applogo::file().exists());
    assert_eq!(applogo::icon().unwrap().rgba, original.rgba);
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
