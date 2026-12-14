//! 2.10 Pin to Top in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: a song pinned from its menu goes first on All Songs
//! and stays first when the sort changes; an album pinned from its card's menu goes first
//! on Albums with a pin on its cover; an artist and a composer go first on their pages, in
//! the order they were pinned; a pinned playlist goes first on Playlists; the pins are kept
//! in player.json, Unpin puts a song back, and a deleted playlist loses its pin.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{musiclib, playerstate};

use crate::player::{Page, Player, SongCol};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// (title, artist, album, composer)
const SONGS: [(&str, &str, &str, &str); 4] = [
    ("Apple Pie", "Ann Archer", "Autumn", "Cole Ames"),
    ("Blue Moon", "Ben Brook", "Breeze", "Dana Burr"),
    ("Cold Rain", "Cara Cole", "Cinder", "Eli Cross"),
    ("Zebra Song", "Zed Zane", "Zenith", "Zoe Zell"),
];

fn song(dir: &Path, n: usize, (title, artist, album, composer): (&str, &str, &str, &str)) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=1", 300 + 40 * n);
    let meta = [
        format!("title={title}"),
        format!("artist={artist}"),
        format!("album={album}"),
        format!("composer={composer}"),
        "genre=Folk".to_string(),
    ];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

pub(crate) fn isolate(tmp: &Path) {
    let _ = std::fs::remove_dir_all(tmp);
    std::fs::create_dir_all(tmp).unwrap();
    std::env::set_var("REALHIRES_RESULTS", tmp.join("results.sqlite"));
    std::env::set_var("REALHIRES_SETTINGS", tmp.join("settings.json"));
    std::env::set_var(musiclib::LIBRARY_ENV, tmp.join("library.sqlite"));
    std::env::set_var(playerstate::PLAYER_ENV, tmp.join("player.json"));
    std::env::set_var(crate::audio::BACKEND_ENV, "null");
    std::env::set_var(realhires::themes::THEMES_ENV, tmp.join("themes.json"));
    std::env::set_var(realhires::smarttabs::TABS_ENV, tmp.join("tabs"));
    std::env::set_var(realhires::covers::COVERS_ENV, tmp.join("covers"));
    std::env::set_var(realhires::trash::TRASH_ENV, tmp.join("trash"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
    std::env::remove_var(realhires::genremap::ENV);
}

pub(crate) struct Drawn {
    pub(crate) texts: Vec<(String, Rect)>,
    /// the round dark badges of the pin on a cover (radius 12), by centre
    pub(crate) badges: Vec<Pos2>,
    /// the AccessKit nodes (label, rect)
    pub(crate) nodes: Vec<(String, Rect)>,
}

pub(crate) fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Drawn {
    fn walk(shape: &egui::Shape, out: &mut Drawn) {
        match shape {
            egui::Shape::Text(t) => out.texts.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Circle(c) if (c.radius - 12.0).abs() < 0.01 && c.fill == Color32::from_black_alpha(150) => {
                out.badges.push(c.center)
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut d = Drawn { texts: vec![], badges: vec![], nodes: vec![] };
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut d));
    if let Some(update) = &out.platform_output.accesskit_update {
        for (_, node) in &update.nodes {
            if let (Some(label), Some(b)) = (node.label(), node.bounds()) {
                d.nodes.push((label.to_string(), Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32))));
            }
        }
    }
    out.drop_without_applying_deltas();
    d
}

pub(crate) fn settle(ctx: &egui::Context, p: &mut Player) -> Drawn {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn button(pos: Pos2, pressed: bool, which: PointerButton) -> Event {
    Event::PointerButton { pos, button: which, pressed, modifiers: Default::default() }
}

pub(crate) fn click_with(ctx: &egui::Context, p: &mut Player, at: Pos2, which: PointerButton) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(at, true, which)]);
    run(ctx, p, vec![button(at, false, which)]);
}

/// Where `text` was last drawn.
pub(crate) fn last(d: &Drawn, text: &str) -> Rect {
    d.texts.iter().rev().find(|(s, _)| s == text).map(|(_, r)| *r).unwrap_or_else(|| {
        panic!("{text:?} is not shown: {:?}", d.texts.iter().map(|t| &t.0).collect::<Vec<_>>())
    })
}

/// Right-click the text `text` and click `entry` in its menu.
fn from_menu(ctx: &egui::Context, p: &mut Player, text: &str, entry: &str) {
    let d = settle(ctx, p);
    click_with(ctx, p, last(&d, text).center(), PointerButton::Secondary);
    let mut at = None;
    for _ in 0..4 {
        if let Some((_, r)) = run(ctx, p, vec![]).nodes.into_iter().find(|(l, _)| l == entry) {
            at = Some(r.center());
            break;
        }
    }
    let at = at.unwrap_or_else(|| panic!("no {entry:?} in the menu of {text:?}"));
    click_with(ctx, p, at, PointerButton::Primary);
    settle(ctx, p);
}

/// The texts among `names` in the order the page shows them (top to bottom, left to right).
pub(crate) fn order(d: &Drawn, names: &[&str]) -> Vec<String> {
    let mut found: Vec<(f32, f32, String)> = names
        .iter()
        .filter_map(|n| d.texts.iter().rev().find(|(s, _)| s == n).map(|(_, r)| ((r.top() / 20.0).round(), r.left(), n.to_string())))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    found.into_iter().map(|f| f.2).collect()
}

#[test]
fn pin_to_top_210_songs_albums_artists_composers_playlists() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    realhires::i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-pins210-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let files: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    let titles: Vec<&str> = SONGS.iter().map(|s| s.0).collect();

    // ---- All Songs: a song pinned from its menu goes first, whatever the sort
    p.go(Page::AllSongs);
    p.song_sort = (SongCol::Title, false);
    assert_eq!(order(&settle(&ctx, &mut p), &titles), ["Apple Pie", "Blue Moon", "Cold Rain", "Zebra Song"]);
    from_menu(&ctx, &mut p, "Zebra Song", "Pin to Top");
    assert!(p.state.is_pinned("song", &files[3]));
    assert!(playerstate::load(None).is_pinned("song", &files[3]), "saved at once");
    assert_eq!(order(&settle(&ctx, &mut p), &titles), ["Zebra Song", "Apple Pie", "Blue Moon", "Cold Rain"]);
    p.song_sort = (SongCol::Title, true);
    assert_eq!(order(&settle(&ctx, &mut p), &titles), ["Zebra Song", "Cold Rain", "Blue Moon", "Apple Pie"]);
    // a second pin goes after the first
    from_menu(&ctx, &mut p, "Blue Moon", "Pin to Top");
    assert_eq!(order(&settle(&ctx, &mut p), &titles), ["Zebra Song", "Blue Moon", "Cold Rain", "Apple Pie"]);
    // Unpin puts it back
    from_menu(&ctx, &mut p, "Zebra Song", "Unpin");
    assert!(!playerstate::load(None).is_pinned("song", &files[3]));
    assert_eq!(order(&settle(&ctx, &mut p), &titles), ["Blue Moon", "Zebra Song", "Cold Rain", "Apple Pie"]);

    // ---- Albums: pinned from the card's menu, first with a pin on its cover
    let albums: Vec<&str> = SONGS.iter().map(|s| s.2).collect();
    p.go(Page::Albums);
    let d = settle(&ctx, &mut p);
    assert_eq!(order(&d, &albums), ["Autumn", "Breeze", "Cinder", "Zenith"]);
    assert!(d.badges.is_empty(), "no pins yet: {:?}", d.badges);
    from_menu(&ctx, &mut p, "Zenith", "Pin to Top");
    let d = settle(&ctx, &mut p);
    assert_eq!(order(&d, &albums), ["Zenith", "Autumn", "Breeze", "Cinder"]);
    let zenith = last(&d, "Zenith");
    assert_eq!(d.badges.len(), 1, "one pinned album: {:?}", d.badges);
    let b = d.badges[0];
    assert!(b.x < zenith.left() + 40.0 && b.y < zenith.top(), "the pin at the top left of Zenith's cover: {b:?}, {zenith:?}");

    // ---- Artists and Composers: first, in the order they were pinned
    let artists: Vec<&str> = SONGS.iter().map(|s| s.1).collect();
    p.go(Page::Artists);
    from_menu(&ctx, &mut p, "Zed Zane", "Pin to Top");
    p.set_pinned("artist", "CARA COLE", true); // names in any case
    let d = settle(&ctx, &mut p);
    assert_eq!(order(&d, &artists), ["Zed Zane", "Cara Cole", "Ann Archer", "Ben Brook"]);
    assert_eq!(d.badges.len(), 2);
    let composers: Vec<&str> = SONGS.iter().map(|s| s.3).collect();
    p.go(Page::Composers);
    from_menu(&ctx, &mut p, "Eli Cross", "Pin to Top");
    assert_eq!(order(&settle(&ctx, &mut p), &composers), ["Eli Cross", "Cole Ames", "Dana Burr", "Zoe Zell"]);

    // ---- Playlists: a pinned playlist first; deleting it takes its pin away
    let first = p.new_playlist("First List", &[files[0].clone()]);
    let second = p.new_playlist("Second List", &[files[1].clone()]);
    p.go(Page::Playlists);
    assert_eq!(order(&settle(&ctx, &mut p), &["First List", "Second List"]), ["First List", "Second List"]);
    p.set_pinned("playlist", &second, true);
    assert_eq!(order(&settle(&ctx, &mut p), &["First List", "Second List"]), ["Second List", "First List"]);
    p.state.delete_playlist(&second);
    assert!(!p.state.is_pinned("playlist", &second));
    assert!(!p.state.is_pinned("playlist", &first));

    // ---- kept in player.json, in their order
    p.save_state();
    let saved = playerstate::load(None);
    assert!(saved.is_pinned("song", &files[1]) && !saved.is_pinned("song", &files[3]));
    assert!(saved.is_pinned("album", &p.lib.albums.iter().find(|a| a.title == "Zenith").unwrap().key));
    assert_eq!(saved.pin_rank("artist", "Zed Zane"), Some(0));
    assert_eq!(saved.pin_rank("artist", "Cara Cole"), Some(1));
    assert!(saved.is_pinned("composer", "eli cross"));
}
