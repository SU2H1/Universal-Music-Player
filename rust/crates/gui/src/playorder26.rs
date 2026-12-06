//! 2.6 item 1at in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: Play on an album, genre or playlist page plays the
//! songs in their order and turns shuffle off; the page's Shuffle still shuffles.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

const TITLES: [&str; 5] = ["First", "Second", "Third", "Fourth", "Fifth"];

fn song(dir: &std::path::Path, n: usize, title: &str) -> String {
    let d = dir.join("In Order");
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=10", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Steady".into(), "album=In Order".into(), format!("track={}", n + 1), "genre=Ambient".into()];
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

/// One frame: the texts drawn and where.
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

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
}

fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(at, true)]);
    run(ctx, p, vec![button(at, false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

/// Clicks the page's pill (Play or Shuffle) on `page`, with shuffle at `mode` before.
fn press(ctx: &egui::Context, p: &mut Player, page: &Page, mode: &str, pill: &str) {
    p.set_shuffle(mode);
    p.go(page.clone());
    let texts = settle(ctx, p);
    // (the page's pill: in the page's header, right of the sidebar; the bar draws icons only)
    let at = texts.iter().find(|(t, r)| t == pill && r.left() > 200.0 && r.top() > 40.0 && r.bottom() < H - 120.0).map(|(_, r)| r.center());
    let at = at.unwrap_or_else(|| panic!("no {pill} on {page:?}: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()));
    click(ctx, p, at);
    if p.is_playing() {
        p.toggle_play();
    }
}

#[test]
fn play_26_plays_in_order_and_turns_shuffle_off() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-playorder26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let songs: Vec<String> = TITLES.iter().enumerate().map(|(n, t)| song(&music, n, t)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == songs.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    let album = p.lib.albums.iter().find(|a| a.title == "In Order").map(|a| a.key.clone()).unwrap();
    let playlist = p.new_playlist("Road Trip", &songs);
    let pages = [Page::Album(album), Page::Group("genres", "Ambient".into()), Page::Playlist(playlist)];
    for page in &pages {
        for mode in ["songs", "album", "off"] {
            press(&ctx, &mut p, page, mode, "Play");
            assert_eq!(p.state.shuffle, "off", "Play on {page:?} with shuffle {mode}");
            assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(songs[0].clone()), "from the first song ({page:?}, {mode})");
            let next = p.queue.as_ref().unwrap().up_next(10);
            assert_eq!(next, songs[1..].to_vec(), "in order ({page:?}, {mode})");
        }
        // the page's Shuffle still shuffles
        press(&ctx, &mut p, page, "off", "Shuffle");
        assert_eq!(p.state.shuffle, "songs", "Shuffle on {page:?}");
    }
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
