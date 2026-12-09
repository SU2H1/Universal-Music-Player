//! 2.6 item 1d in the egui player (the tests; built in the Rust app only, as the user
//! decided on 2026-12-03), headlessly in a 1024 x 768 window like the CI runners' screens.
//!
//! 1d: wherever a song's or an album's genre is shown it is a link to that genre's page
//! (the album page's line under the title, Now Playing's Details, Playback info's Track
//! section and the Genre column of the song lists), and a field of several genres ("Pop
//! Rap;Trap") is split into its genres: each its own link, and the song under each on the
//! Genres page.  "R&B" is never cut.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{NpTab, Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// The songs: (title, album, genre).
const SONGS: [(&str, &str, &str); 4] = [
    ("City Lights", "Night Moves", "Pop Rap;Trap"),
    ("Low End", "Night Moves", "Pop Rap;Trap"),
    ("Bassline", "Basement", "Trap"),
    ("Velvet", "Smooth", "R&B"),
];

fn song(dir: &std::path::Path, n: usize, (title, album, genre): (&str, &str, &str)) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=120", 300 + 40 * n);
    let meta = [
        format!("title={title}"),
        format!("artist={album} Band"),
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

/// A player with the songs read into its library; the songs' paths.
fn player(ctx: &egui::Context, tmp: &std::path::Path) -> (Player, Vec<String>) {
    let music = tmp.join("Music");
    let paths: Vec<String> = SONGS.iter().enumerate().map(|(n, s)| song(&music, n, *s)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    realhires::settings::save(&cfg, None).unwrap();
    let mut p = Player::new(ctx, cfg, vec![]);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == SONGS.len() && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    (p, paths)
}

/// One frame of the 1024 x 768 window with these events: every text drawn and where.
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

/// A few frames (windows and grids settle), then the texts drawn.
fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

fn names(texts: &[(String, Rect)]) -> Vec<&str> {
    texts.iter().map(|(t, _)| t.as_str()).collect()
}

fn has(texts: &[(String, Rect)], s: &str) -> bool {
    texts.iter().any(|(t, _)| t == s)
}

fn at(texts: &[(String, Rect)], s: &str) -> Rect {
    texts.iter().find(|(t, _)| t == s).unwrap_or_else(|| panic!("no {s:?} in {:?}", names(texts))).1
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() }
}

/// A click: the press and the release in separate frames, then the pointer away.
fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![button(at, true)]);
    run(ctx, p, vec![button(at, false)]);
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

fn genre_page(name: &str) -> Page {
    Page::Group("genres", name.into())
}

fn album_page(p: &Player, title: &str) -> Page {
    Page::Album(p.lib.albums.iter().find(|a| a.title == title).expect("the album").key.clone())
}

/// Every place 1d makes a link, in the language in use (`ja`: the labels in Japanese).
fn genre_links_lead_to_their_pages(ctx: &egui::Context, p: &mut Player, paths: &[String], ja: bool) {
    // ---- the Genres page: the song of two genres under both, never "Pop Rap;Trap"
    let groups: Vec<(String, usize)> = p.lib.genres.iter().map(|g| (g.name.clone(), g.tracks.len())).collect();
    assert_eq!(groups, [("Pop Rap", 2), ("R&B", 1), ("Trap", 3)].map(|(n, c)| (n.to_string(), c)));
    p.go(Page::Genres);
    settle(ctx, p);
    let cards: Vec<String> = p.group_cards.iter().map(|c| c.0.clone()).collect();
    assert_eq!(cards, ["Pop Rap", "R&B", "Trap"]);
    for genre in ["Pop Rap", "Trap"] {
        let card = p.group_cards.iter().find(|c| c.0 == genre).unwrap().1;
        click(ctx, p, card.min + vec2(card.width() / 2.0, card.width() / 2.0));
        assert_eq!(p.page, genre_page(genre));
        let t = settle(ctx, p);
        assert!(has(&t, "City Lights") && has(&t, "Low End"), "{genre}: {:?}", names(&t));
        assert_eq!(has(&t, "Bassline"), genre == "Trap", "{genre}: {:?}", names(&t));
        p.go(Page::Genres);
        settle(ctx, p);
    }

    // ---- the album page's line under the title: each genre a link, the rest plain
    for genre in ["Pop Rap", "Trap"] {
        p.go(album_page(p, "Night Moves"));
        let t = settle(ctx, p);
        let link = at(&t, genre);
        let rest = t.iter().find(|(s, r)| s.starts_with(" · ") && (r.center().y - link.center().y).abs() < 4.0);
        let song_count = if ja { "2曲" } else { "2 songs" };
        assert!(rest.is_some_and(|(s, _)| s.contains(song_count)), "{:?}", names(&t));
        assert!(has(&t, ";"), "the field's own separator between the links: {:?}", names(&t));
        click(ctx, p, link.center());
        assert_eq!(p.page, genre_page(genre), "the album page's {genre}");
    }

    // ---- the Genre column of a song list: each genre of the cell a link
    p.go(album_page(p, "Night Moves"));
    let t = settle(ctx, p);
    let cell = at(&t, "Pop Rap;Trap");
    click(ctx, p, pos2(cell.right() - 6.0, cell.center().y));
    assert_eq!(p.page, genre_page("Trap"), "the Genre column's Trap");
    p.go(album_page(p, "Night Moves"));
    let t = settle(ctx, p);
    let cell = at(&t, "Pop Rap;Trap");
    click(ctx, p, pos2(cell.left() + 6.0, cell.center().y));
    assert_eq!(p.page, genre_page("Pop Rap"), "the Genre column's Pop Rap");
    // 2.9.1 (the user's report on a genre page): the Artist and Album cells are links too
    p.go(genre_page("Trap"));
    let t = settle(ctx, p);
    click(ctx, p, at(&t, "Basement Band").center());
    assert_eq!(p.page, Page::Group("artists", "Basement Band".into()), "the Artist column's link");
    p.go(genre_page("Trap"));
    let t = settle(ctx, p);
    click(ctx, p, at(&t, "Basement").center());
    assert_eq!(p.page, album_page(p, "Basement"), "the Album column's link");

    // ---- Now Playing's Details: the Genre row's genres are links
    let city = paths[0].clone();
    p.play_list(vec![city.clone()], Some(&city), "Night Moves");
    p.toggle_play();
    p.go(Page::NowPlaying);
    p.set_np_tab(NpTab::Details);
    let t0 = Instant::now();
    while p.np_hits.genre_links.len() < 2 {
        assert!(t0.elapsed() < Duration::from_secs(30), "no genre links in Details: {:?}", p.np_hits.details);
        run(ctx, p, vec![]);
    }
    settle(ctx, p);
    let label = if ja { "ジャンル" } else { "Genre" };
    assert!(p.np_hits.details.iter().any(|l| *l == format!("{label}: Pop Rap;Trap")), "{:?}", p.np_hits.details);
    let shown: Vec<String> = p.np_hits.genre_links.iter().map(|(_, g)| g.clone()).collect();
    assert_eq!(shown, ["Pop Rap", "Trap"]);
    let trap = p.np_hits.genre_links[1].0.center();
    click(ctx, p, trap);
    assert_eq!(p.page, genre_page("Trap"), "Details' Trap");
    p.go(Page::NowPlaying);
    settle(ctx, p);
    let pop = p.np_hits.genre_links[0].0.center();
    click(ctx, p, pop);
    assert_eq!(p.page, genre_page("Pop Rap"), "Details' Pop Rap");

    // ---- Playback info's Track section (over a page that shows no genre); paused, so the
    // window's Output section cannot change size (and move the link, the window being centred)
    // while the click is under way, as it did on the slower CI runners
    if p.is_playing() {
        p.toggle_play();
    }
    p.go(Page::Albums);
    p.open_info();
    let t = settle(ctx, p);
    assert!(has(&t, if ja { "再生情報" } else { "Playback info" }), "{:?}", names(&t));
    // the Track section may lie below the window's list (the linux-arm64 runner): scroll the
    // list until the link is shown, and click only its shown part
    let shown_trap = |p: &Player| {
        p.info.as_ref().and_then(|w| w.genre_links.iter().find(|(r, g)| g == "Trap" && r.is_positive()).map(|(r, _)| *r))
    };
    let title = at(&t, if ja { "再生情報" } else { "Playback info" });
    let mut steps = 0;
    while shown_trap(p).is_none() {
        assert!(steps < 40, "Playback info's Trap is never shown: {:?}", p.info.as_ref().map(|w| &w.genre_links));
        let over = pos2(title.center().x, title.bottom() + 200.0);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -60.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Default::default(),
        };
        run(ctx, p, vec![Event::PointerMoved(over), wheel]);
        settle(ctx, p);
        steps += 1;
    }
    // the window has its size once the link stays where it is for a whole settle
    let mut last = shown_trap(p);
    for _ in 0..40 {
        settle(ctx, p);
        if shown_trap(p) == last {
            break;
        }
        last = shown_trap(p);
    }
    let spot = shown_trap(p).unwrap().center();
    let before = run(ctx, p, vec![]);
    let near: Vec<(&str, Rect)> = before.iter().filter(|(_, r)| r.expand(40.0).contains(spot)).map(|(t, r)| (t.as_str(), *r)).collect();
    let layer = ctx.layer_id_at(spot);
    click(ctx, p, spot);
    assert_eq!(
        p.page,
        genre_page("Trap"),
        "Playback info's Trap at {spot:?} of {:?}; on top there: {layer:?}; texts near it: {near:?}; every text: {:?}",
        p.info.as_ref().map(|w| &w.genre_links),
        names(&before)
    );
    p.info = None;
    settle(ctx, p);

    // ---- R&B is one genre and one link
    let velvet = paths[3].clone();
    p.play_list(vec![velvet.clone()], Some(&velvet), "Smooth");
    p.toggle_play();
    p.go(Page::NowPlaying);
    p.set_np_tab(NpTab::Details);
    let t0 = Instant::now();
    while p.np_hits.genre_links.iter().map(|(_, g)| g.as_str()).collect::<Vec<_>>() != ["R&B"] {
        assert!(t0.elapsed() < Duration::from_secs(30), "R&B: {:?}", p.np_hits.genre_links);
        run(ctx, p, vec![]);
    }
    settle(ctx, p);
    let rnb = p.np_hits.genre_links[0].0.center();
    click(ctx, p, rnb);
    assert_eq!(p.page, genre_page("R&B"));
    p.toggle_play();
}

#[test]
fn genres_26_genre_links_and_split_genres() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-genres26-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let (mut p, paths) = player(&ctx, &tmp);
    genre_links_lead_to_their_pages(&ctx, &mut p, &paths, false);

    // renaming a genre changes only that genre in a field of several, with its separator
    p.retag_group("genres", &["Trap".to_string()], "Drill", false).unwrap();
    match p.confirm.take() {
        Some(crate::player::ConfirmAction::RetagGroup { paths: changed, values, from, .. }) => {
            let mut got: Vec<(String, String)> = changed.into_iter().zip(values).collect();
            got.sort();
            let mut want = vec![(paths[2].clone(), "Drill".to_string()), (paths[0].clone(), "Pop Rap;Drill".to_string())];
            want.push((paths[1].clone(), "Pop Rap;Drill".to_string()));
            want.sort();
            assert_eq!((got, from), (want, vec!["Trap".to_string()]));
        }
        _ => panic!("no question before the files are changed"),
    }
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn genres_26_genre_links_in_japanese() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("ja");
    let tmp = std::env::temp_dir().join(format!("rhr-genres26-ja-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let (mut p, paths) = player(&ctx, &tmp);
    genre_links_lead_to_their_pages(&ctx, &mut p, &paths, true);
    i18n::set_thread_language("en");
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
