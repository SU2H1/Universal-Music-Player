//! 2.6 items 2a and 2b in the egui player (the tests; Rust app only), headlessly in a
//! 1024 x 768 window like the CI runners' screens.
//!
//! 2a: the Search page's Albums are their covers (jackets) with the title and artist under
//! them, as on the Albums page; a click opens the album.
//! 2b: the closest match comes first in the Artists, Albums and Genres rows: typing "R&B"
//! lists the genre R&B before the genres that only hold it.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// The songs: (title, artist, album, genre).  "Starboy" has a cover.png in its folder.
const SONGS: [(&str, &str, &str, &str); 8] = [
    ("Velvet", "Smooth Band", "Smooth", "Contemporary R&B"),
    ("Silk", "Smooth Band", "Smooth", "Contemporary R&B"),
    ("Honey", "Soul Trio", "Sweet", "R&B/Soul"),
    ("Rain", "Soul Trio", "Sweet", "R&B"),
    ("Starboy", "The Weeknd", "Starboy", "Pop"),
    ("Starboy (Remix)", "The Weeknd Tribute Band", "Starboy Remixes", "Pop"),
    ("Remix Two", "The Weeknd Tribute Band", "Starboy Remixes", "Pop"),
    ("Night", "Tribute to The Weeknd", "Nights", "Electronic"),
];

fn song(dir: &std::path::Path, n: usize, (title, artist, album, genre): (&str, &str, &str, &str)) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{:02}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=10", 300 + 40 * n);
    let meta = [
        format!("title={title}"),
        format!("artist={artist}"),
        format!("album={album}"),
        format!("track={}", n + 1),
        format!("genre={genre}"),
    ];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

/// The test's own files (results, settings, library, player state, themes…) in `tmp`.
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

/// What one frame drew: the texts and where, and where pictures (covers) were painted.
#[derive(Default)]
struct Drawn {
    texts: Vec<(String, Rect)>,
    pictures: Vec<Rect>,
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Drawn {
    fn walk(shape: &egui::Shape, out: &mut Drawn) {
        match shape {
            egui::Shape::Text(t) => out.texts.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Rect(r) if r.fill_texture_id() != egui::TextureId::default() => out.pictures.push(r.rect),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut d = Drawn::default();
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut d));
    out.drop_without_applying_deltas();
    d
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Drawn {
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

/// Types `text` into the search bar as the app takes it (after its pause): the Search page.
fn search(ctx: &egui::Context, p: &mut Player, text: &str) -> Drawn {
    p.search = text.into();
    p.search_due = Some(Instant::now());
    let d = settle(ctx, p);
    assert_eq!((p.page.clone(), p.search_query.as_str()), (Page::Search, text));
    d
}

/// The names of the Artists or Genres row in the order drawn.
fn row(p: &Player, kind: &str) -> Vec<String> {
    p.search_memo.links.iter().filter(|l| l.0 == kind).map(|l| l.1.clone()).collect()
}

/// The Albums row's titles in the order the Search page found them.
fn album_titles(p: &mut Player) -> Vec<String> {
    let hits = p.search_hits();
    hits.albums.iter().map(|a| p.lib.albums[*a].title.clone()).collect()
}

#[test]
fn search_26_album_covers_and_the_closest_match_first() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-search2ab-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let _paths: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
    let png = music.join("Starboy").join("cover.png").to_string_lossy().into_owned();
    let st = Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=300x300", "-frames:v", "1", &png])
        .status()
        .unwrap();
    assert!(st.success());
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }

    // 2b: "R&B" lists the genre R&B first, then R&B/Soul (starts with it), then the genres
    // that hold it as a word
    search(&ctx, &mut p, "R&B");
    assert_eq!(row(&p, "genres"), ["R&B", "R&B/Soul", "Contemporary R&B"]);
    // artists and albums the same way: The Weeknd before the names that only hold it
    search(&ctx, &mut p, "the weeknd");
    assert_eq!(row(&p, "artists"), ["The Weeknd", "The Weeknd Tribute Band", "Tribute to The Weeknd"]);
    search(&ctx, &mut p, "starboy");
    assert_eq!(album_titles(&mut p), ["Starboy", "Starboy Remixes"]);

    // 2a: the albums are their covers with the title under them; Starboy's picture is drawn
    let mut drawn = Drawn::default();
    let t0 = Instant::now();
    loop {
        let d = settle(&ctx, &mut p);
        let title = d.texts.iter().find(|(t, r)| t == "Starboy" && r.top() > 100.0).map(|(_, r)| *r);
        if let Some(title) = title {
            if d.pictures.iter().any(|c| c.width() >= 140.0 && (c.left() - title.left()).abs() < 2.0 && c.bottom() <= title.top()) {
                drawn = d;
                break;
            }
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "no cover on the Search page: {:?}", d.texts.iter().map(|t| &t.0).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(50));
    }
    let cover = drawn.pictures.iter().find(|c| c.width() >= 140.0).copied().unwrap();
    assert!((cover.width() - cover.height()).abs() < 1.0, "a square jacket: {cover:?}");
    // a click on the cover opens the album
    click(&ctx, &mut p, cover.center());
    assert!(matches!(&p.page, Page::Album(k) if p.lib.albums.iter().any(|a| &a.key == k && a.title == "Starboy")), "{:?}", p.page);

    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
