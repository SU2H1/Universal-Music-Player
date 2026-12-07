//! 2.6 item 1i in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: the edge between two column headings of a song
//! list can be dragged (the pointer turns into a left-right arrow on it), which makes the
//! column to its left wider or narrower but never narrower than its heading needs, without
//! sorting; a double-click fits the column to its widest text; the widths are kept per kind
//! of list in player.json ("column_widths"), and the headings' menu's Reset columns forgets
//! them.  `fit_columns()`: set widths kept, the other columns sharing what is left.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::pages::fit_columns;
use crate::player::{Page, Player, SongCol};

const W: f32 = 1024.0;
const H: f32 = 768.0;

const LONG_ARTIST: &str = "The Extraordinarily Long-Named Orchestra of Somewhere";

/// The songs: (title, artist).
const SONGS: [(&str, &str); 3] = [("Short", "Ab"), ("Middle", "Cee Dee"), ("Long", LONG_ARTIST)];

fn song(dir: &std::path::Path, n: usize, (title, artist): (&str, &str)) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=5", 300 + 40 * n);
    let meta = [format!("title={title}"), format!("artist={artist}"), "album=Widths".to_string(), format!("track={}", n + 1)];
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

/// One frame: the texts drawn and where, and the pointer's shape.
fn frame(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> (Vec<(String, Rect)>, egui::CursorIcon) {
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
    let cursor = out.platform_output.cursor_icon;
    out.drop_without_applying_deltas();
    (texts, cursor)
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
    frame(ctx, p, events).0
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn button(pos: Pos2, b: PointerButton, pressed: bool) -> Event {
    Event::PointerButton { pos, button: b, pressed, modifiers: Default::default() }
}

fn away(ctx: &egui::Context, p: &mut Player) {
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

fn click_with(ctx: &egui::Context, p: &mut Player, at: Pos2, b: PointerButton) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(at, b, true)]);
    run(ctx, p, vec![button(at, b, false)]);
}

/// A drag from `at` by `dx`, in steps, the release in a later frame.
fn drag(ctx: &egui::Context, p: &mut Player, at: Pos2, dx: f32) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(at, PointerButton::Primary, true)]);
    for k in 1..=8 {
        run(ctx, p, vec![Event::PointerMoved(at + vec2(dx * k as f32 / 8.0, 0.0))]);
    }
    run(ctx, p, vec![button(at + vec2(dx, 0.0), PointerButton::Primary, false)]);
    away(ctx, p);
    settle(ctx, p);
}

/// The heading of a column of the table drawn last, and the edge at its right.
fn head(p: &Player, col: SongCol) -> (Rect, Option<Rect>) {
    p.col_heads.iter().find(|h| h.0 == col).map(|h| (h.1, h.2)).unwrap_or_else(|| panic!("no {col:?} heading: {:?}", p.col_heads))
}

fn saved_width(tmp: &std::path::Path, col: &str) -> Option<f64> {
    let text = std::fs::read_to_string(tmp.join("player.json")).ok()?;
    let v = realhires::json::parse(&text).ok()?;
    v.get("column_widths")?.get("songs")?.get(col)?.as_f64()
}

#[test]
fn fit_26_set_widths_kept_and_the_others_share() {
    let sum = |v: &[f32]| v.iter().sum::<f32>();
    // none set: shared by the shares
    let w = fit_columns(600.0, &[(3.0, None, 40.0), (2.0, None, 40.0), (1.0, None, 40.0)]);
    assert!((w[0] - 300.0).abs() < 0.01 && (w[1] - 200.0).abs() < 0.01 && (w[2] - 100.0).abs() < 0.01, "{w:?}");
    // one set: kept, the others share the rest
    let w = fit_columns(600.0, &[(3.0, Some(400.0), 40.0), (2.0, None, 40.0), (2.0, None, 40.0)]);
    assert_eq!(w, [400.0, 100.0, 100.0]);
    // all set: the last one shares, so the table still fills the width
    let w = fit_columns(600.0, &[(3.0, Some(100.0), 40.0), (2.0, Some(100.0), 40.0), (2.0, Some(50.0), 40.0)]);
    assert_eq!(w, [100.0, 100.0, 400.0]);
    // a sharing column whose share is below its smallest width gets that width, the
    // others share the rest (and the set width stays)
    let w = fit_columns(600.0, &[(3.0, Some(400.0), 40.0), (2.0, None, 40.0), (0.5, None, 60.0)]);
    assert!((w[0] - 400.0).abs() < 0.01 && (w[2] - 60.0).abs() < 0.01 && (sum(&w) - 600.0).abs() < 0.01, "{w:?}");
    // too narrow: the sharing ones at their smallest first, then the set ones shrink
    let w = fit_columns(300.0, &[(3.0, Some(400.0), 40.0), (2.0, None, 50.0), (2.0, None, 50.0)]);
    assert!((w[1] - 50.0).abs() < 0.01 && (w[2] - 50.0).abs() < 0.01 && (sum(&w) - 300.0).abs() < 0.01, "{w:?}");
    // a set width is never below the column's smallest, even when nothing fits
    let w = fit_columns(100.0, &[(3.0, Some(10.0), 40.0), (2.0, None, 50.0), (2.0, None, 50.0)]);
    assert_eq!(w, [40.0, 50.0, 50.0]);
    assert!(fit_columns(500.0, &[]).is_empty());
}

#[test]
fn columns_26_dragged_wider_narrower_fitted_and_reset() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-colwidths26-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let paths: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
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
    p.go(Page::AllSongs);
    settle(&ctx, &mut p);
    let sort = p.sort_of("songs");
    let (title, edge) = head(&p, SongCol::Title);
    let edge = edge.expect("an edge right of Title");
    assert!((edge.center().x - title.right()).abs() < 0.5, "the edge sits on the line between the headings");
    // the last column has no edge
    assert!(p.col_heads.last().is_some_and(|h| h.2.is_none()), "{:?}", p.col_heads);

    // ---- the pointer turns into a left-right arrow on the edge
    let (_, cursor) = frame(&ctx, &mut p, vec![Event::PointerMoved(edge.center())]);
    assert_eq!(cursor, egui::CursorIcon::ResizeHorizontal);
    away(&ctx, &mut p);

    // ---- dragged 80 points to the right: Title is 80 points wider, kept, saved, not sorted
    let (artist_before, _) = head(&p, SongCol::Artist);
    drag(&ctx, &mut p, edge.center(), 80.0);
    let want = (title.width() + 80.0).round() as f64;
    let set = p.state.column_width("songs", "title").expect("Title's width kept");
    assert!((set - want).abs() <= 1.0, "{set} {want}");
    assert_eq!(saved_width(&tmp, "title"), Some(set), "saved in player.json");
    let (title2, _) = head(&p, SongCol::Title);
    assert!((title2.width() - set as f32).abs() < 0.5, "{title2:?} {set}");
    let (artist2, _) = head(&p, SongCol::Artist);
    assert!(artist2.width() < artist_before.width(), "the other columns share less: {artist_before:?} {artist2:?}");
    let last = p.col_heads.last().unwrap().1;
    assert!(last.right() <= W + 0.5, "the table still fits the window: {last:?}");
    assert_eq!(p.sort_of("songs"), sort, "dragging an edge never sorts");
    assert!(p.col_drag.is_none());

    // ---- dragged far to the left: Artist stops at the width its heading needs
    let (_, artist_edge) = head(&p, SongCol::Artist);
    drag(&ctx, &mut p, artist_edge.unwrap().center(), -600.0);
    let texts = settle(&ctx, &mut p);
    let (artist3, _) = head(&p, SongCol::Artist);
    let heading = texts.iter().find(|(t, r)| t.starts_with("Artist") && artist3.contains(r.center())).expect("the Artist heading").1;
    assert!(artist3.width() >= 32.0 && heading.right() <= artist3.right(), "{artist3:?} {heading:?}");
    assert!((p.state.column_width("songs", "artist").unwrap() as f32 - artist3.width()).abs() <= 1.0);

    // ---- a double-click on the edge fits Artist to its widest name
    let (_, artist_edge) = head(&p, SongCol::Artist);
    let at = artist_edge.unwrap().center();
    click_with(&ctx, &mut p, at, PointerButton::Primary);
    click_with(&ctx, &mut p, at, PointerButton::Primary);
    away(&ctx, &mut p);
    settle(&ctx, &mut p);
    let widest = ctx.fonts_mut(|f| f.layout_no_wrap(LONG_ARTIST.to_string(), crate::look::text(12.5), egui::Color32::WHITE).size().x);
    let fitted = p.state.column_width("songs", "artist").unwrap() as f32;
    assert!((fitted - (widest + 12.0).ceil()).abs() <= 1.0, "{fitted} {widest}");
    let texts = settle(&ctx, &mut p);
    assert!(texts.iter().any(|(t, _)| t == LONG_ARTIST), "the long name shown whole");
    assert_eq!(p.sort_of("songs"), sort);

    // ---- another kind of list keeps its own widths
    let album = p.lib.albums.iter().find(|a| a.title == "Widths").map(|a| a.key.clone()).unwrap();
    p.go(Page::Album(album));
    settle(&ctx, &mut p);
    assert!(p.state.column_width("album", "title").is_none());
    p.go(Page::AllSongs);
    settle(&ctx, &mut p);

    // ---- Reset columns in the headings' menu shares the width again
    let (title4, _) = head(&p, SongCol::Title);
    click_with(&ctx, &mut p, title4.center(), PointerButton::Secondary);
    let texts = settle(&ctx, &mut p);
    let reset = texts.iter().find(|(t, _)| t == "Reset columns").expect("the headings' menu").1;
    click_with(&ctx, &mut p, reset.center(), PointerButton::Primary);
    away(&ctx, &mut p);
    settle(&ctx, &mut p);
    assert!(p.state.column_width("songs", "title").is_none() && p.state.column_width("songs", "artist").is_none());
    assert_eq!(saved_width(&tmp, "title"), None);
    let (title5, _) = head(&p, SongCol::Title);
    assert!((title5.width() - title.width()).abs() < 0.5, "back to the shared width: {title:?} {title5:?}");

    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
