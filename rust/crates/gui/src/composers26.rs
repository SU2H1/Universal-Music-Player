//! 2.6 items 1t and 1u in the egui player (the tests; built in the Rust app only, as the
//! user decided on 2026-12-03), headlessly in a 1024 x 768 window like the CI runners'
//! screens.
//!
//! 1t: the songs without a composer are a folder card at the very end of the Composers
//! page, "Songs without a composer" with its number of songs, and a click opens their
//! songs as any composer's page; the same for the songs without a genre on the Genres
//! page ("Songs without a genre").  The group keeps its stored name ("Unknown Composer"),
//! the page is the same whether the Library page shows tiles or a list, the page's search
//! box finds the card by its label, and the folder of the songs without a genre can be
//! dragged onto a genre but takes none.  1u: the built-in theme "Mainstream" chosen in
//! Settings → Appearance colours the app at once.

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::look;
use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

/// The songs: (title, album, composer, genre); "" means the tag is not there.
const SONGS: [(&str, &str, &str, &str); 6] = [
    ("Fugue", "Organ Works", "Bach", "Classical"),
    ("Serenade", "Night Music", "Mozart", "Classical"),
    ("Spring", "Seasons", "Vivaldi", "World"),
    ("Time", "Inception", "Zimmer", "Soundtrack"),
    ("Untitled Demo", "Demos", "", ""),
    ("Blue Hour", "Late Set", "", "Jazz"),
];

fn song(dir: &std::path::Path, n: usize, (title, album, composer, genre): (&str, &str, &str, &str)) -> String {
    let d = dir.join(album);
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=1", 300 + 40 * n);
    let mut meta = vec![format!("title={title}"), format!("artist={album} Band"), format!("album={album}"), "track=1".to_string()];
    if !composer.is_empty() {
        meta.push(format!("composer={composer}"));
    }
    if !genre.is_empty() {
        meta.push(format!("genre={genre}"));
    }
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

/// A player with the six songs read into its library.
fn player(ctx: &egui::Context, tmp: &std::path::Path) -> Player {
    let music = tmp.join("Music");
    for (n, s) in SONGS.iter().enumerate() {
        song(&music, n, *s);
    }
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
    p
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

/// Frames until the grouping page's cards stand still (a grid scrolls on for a few frames
/// after a wheel step), then the texts of the page (not the sidebar's or the playback bar's).
fn page(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    let mut last: Vec<Rect> = vec![];
    let mut all = vec![];
    for _ in 0..200 {
        all = run(ctx, p, vec![]);
        let now: Vec<Rect> = p.group_cards.iter().map(|c| c.1).collect();
        if now == last {
            break;
        }
        last = now;
    }
    let side = p.layout_ui.sidebar_rect.expect("the sidebar");
    let (top, bottom) = if p.state.layout.bar_bottom() { (0.0, H - 70.0) } else { (70.0, H) };
    all.into_iter()
        .filter(|(_, r)| (r.left() >= side.right() || r.right() <= side.left()) && r.top() >= top && r.bottom() <= bottom)
        .collect()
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

fn wheel(dy: f32) -> Event {
    Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, dy),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    }
}

/// The card of `name` as the page shows it, and whether it was drawn as a folder.
fn card(p: &Player, name: &str) -> Option<(Rect, bool)> {
    p.group_cards.iter().find(|c| c.0 == name).map(|c| (c.1, c.2))
}

/// A card shown whole (its cover and both lines under it: 44 px).
fn whole(r: Rect) -> bool {
    (r.height() - (r.width() + 44.0)).abs() < 1.0
}

/// The middle of a card's cover (the card shown whole).
fn cover_mid(r: Rect) -> Pos2 {
    r.min + vec2(r.width() / 2.0, r.width() / 2.0)
}

/// Wheel down over the grid until the card of `name` shows whole; the page's texts then.
fn scroll_to(ctx: &egui::Context, p: &mut Player, name: &str) -> Vec<(String, Rect)> {
    let mut t = page(ctx, p);
    for _ in 0..30 {
        if card(p, name).is_some_and(|(r, _)| whole(r)) {
            run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
            return page(ctx, p);
        }
        run(ctx, p, vec![Event::PointerMoved(pos2(W * 0.6, H * 0.55)), wheel(-120.0)]);
        t = page(ctx, p);
    }
    panic!("the card of {name} never showed whole: {:?} {:?}", p.group_cards, names(&t));
}

/// The text `s` drawn under the cover of the card `r` (its name or its counts).
fn under(texts: &[(String, Rect)], s: &str, r: Rect) -> bool {
    texts.iter().any(|(t, x)| t == s && x.left() >= r.left() - 1.0 && x.right() <= r.right() + 1.0 && x.top() >= r.top() + r.width())
}

/// The order of the groups the page shows, as stored.
fn order(p: &Player, kind: &str) -> Vec<String> {
    p.lib.groups(kind).iter().map(|g| g.name.clone()).collect()
}

/// Open the Library page's entry `entry` (a tile, or a row of the list).
fn open_from_library(ctx: &egui::Context, p: &mut Player, entry: &str) {
    p.go(Page::Library);
    let t = page(ctx, p);
    click(ctx, p, at(&t, entry).center());
}

#[test]
fn composers_26_songs_without_a_composer_or_genre_are_a_folder_at_the_end() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-composers26-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let mut p = player(&ctx, &tmp);

    // ---- the stored names stay; only the place changes (the core sorts them by name, under "U")
    let by_name: Vec<String> = musiclib::composers(&p.lib.tracks).into_iter().map(|g| g.name).collect();
    assert_eq!(by_name, ["Bach", "Mozart", "Unknown Composer", "Vivaldi", "Zimmer"]);
    assert_eq!(order(&p, "composers"), ["Bach", "Mozart", "Vivaldi", "Zimmer", "Unknown Composer"]);
    assert_eq!(order(&p, "genres"), ["Classical", "Jazz", "Soundtrack", "World", "Unknown Genre"]);
    assert_eq!(order(&p, "years"), ["Unknown Year"], "Years as before");
    assert_eq!(p.lib.find_group("composers", "Unknown Composer"), Some(4));

    // ---- the Composers page, opened from the Library page as tiles and as a list
    for layout in ["Tiles", "List"] {
        p.set_library_layout(layout);
        assert_eq!(p.scanner.cfg.library_layout, layout);
        open_from_library(&ctx, &mut p, "Composers");
        assert_eq!(p.page, Page::Composers, "{layout}");
        // at the top (the grid keeps where the last round scrolled it; 2.6's two hint lines
        // leave it less room)
        page(&ctx, &mut p);
        run(&ctx, &mut p, vec![Event::PointerMoved(pos2(W * 0.6, H * 0.55)), wheel(4000.0)]);
        let t = page(&ctx, &mut p);
        // (2.6, 1o: with the hint on choosing composers after it)
        assert!(t.iter().any(|(x, _)| x.starts_with("5 composers")), "{:?}", names(&t));
        // the first cards: the composers by name, each a mosaic of covers
        let (bach, folder) = card(&p, "Bach").expect("Bach's card");
        assert!(!folder && whole(bach) && under(&t, "Bach", bach) && under(&t, "1 album · 1 song", bach), "{:?}", names(&t));
        // scrolled to the end: the folder card is the very last, after Zimmer
        let t = scroll_to(&ctx, &mut p, "Unknown Composer");
        let (last, folder) = card(&p, "Unknown Composer").unwrap();
        assert_eq!(p.group_cards.last().map(|c| c.0.as_str()), Some("Unknown Composer"), "{layout}: {:?}", p.group_cards);
        assert!(folder, "drawn as a folder");
        assert!(p.group_cards.iter().filter(|c| c.0 != "Unknown Composer").all(|c| !c.2), "only the one folder");
        let (zimmer, _) = card(&p, "Zimmer").expect("Zimmer's card beside it");
        assert!(zimmer.left() < last.left() && (zimmer.top() - last.top()).abs() < 1.0, "{zimmer:?} {last:?}");
        assert!(under(&t, "Songs without a composer", last), "{:?}", names(&t));
        assert!(under(&t, "2 songs", last), "only its number of songs: {:?}", names(&t));
        assert!(!has(&t, "Unknown Composer"), "the stored name is not shown: {:?}", names(&t));
        // a click opens its songs, as any composer's page
        click(&ctx, &mut p, cover_mid(last));
        assert_eq!(p.page, Page::Group("composers", "Unknown Composer".into()), "{layout}");
        let t = page(&ctx, &mut p);
        assert!(has(&t, "Songs without a composer") && has(&t, "2 songs"), "{:?}", names(&t));
        assert!(has(&t, "Untitled Demo") && has(&t, "Blue Hour") && !has(&t, "Fugue"), "{:?}", names(&t));
        assert!(!t.iter().any(|(s, _)| s.starts_with("Composer ·")), "{:?}", names(&t));
        assert_eq!(p.page_label(&p.page.clone()), "Songs without a composer", "the back link's name");
        p.go_back();
        assert_eq!(p.page, Page::Composers);
    }

    // ---- Play on its page plays its songs, "Playing from Songs without a composer"
    p.go(Page::Group("composers", "Unknown Composer".into()));
    let t = page(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "Play").center());
    let mut queued = p.queue.as_ref().map(|q| q.order.clone()).unwrap_or_default();
    queued.sort();
    let mut want: Vec<String> =
        p.lib.groups("composers").last().unwrap().tracks.iter().map(|t| t.path.clone()).collect();
    want.sort();
    assert_eq!(queued, want);
    assert_eq!(crate::player::shown_queue_name(&p.queue_name), "Songs without a composer");
    p.toggle_play(); // paused: the bar's texts stay as they are

    // ---- the page's search box (1ac) finds the card by its label, and by its stored name
    p.go(Page::Composers);
    p.set_page_text("without");
    let t = page(&ctx, &mut p);
    let shown: Vec<&str> = p.group_cards.iter().map(|c| c.0.as_str()).collect();
    assert_eq!(shown, ["Unknown Composer"]);
    assert!(t.iter().any(|(x, _)| x.starts_with("1 of 5 composers")) && has(&t, "Songs without a composer"), "{:?}", names(&t));
    p.set_page_text("unknown");
    page(&ctx, &mut p);
    assert_eq!(p.group_cards.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["Unknown Composer"]);
    p.set_page_text("zimmer");
    page(&ctx, &mut p);
    assert_eq!(p.group_cards.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["Zimmer"]);
    p.set_page_text("");

    // ---- the Genres page: "Songs without a genre" last, its one song
    p.go(Page::Genres);
    let t = scroll_to(&ctx, &mut p, "Unknown Genre");
    let (last, folder) = card(&p, "Unknown Genre").unwrap();
    assert_eq!(p.group_cards.last().map(|c| c.0.as_str()), Some("Unknown Genre"), "{:?}", p.group_cards);
    assert!(folder && under(&t, "Songs without a genre", last) && under(&t, "1 song", last), "{:?}", names(&t));
    assert!(!has(&t, "Unknown Genre"), "{:?}", names(&t));
    let (world, _) = card(&p, "World").expect("World's card beside it");
    assert!(world.left() < last.left() && (world.top() - last.top()).abs() < 1.0, "{world:?} {last:?}");

    // the folder takes no genres: World dropped onto it does nothing
    let (from, to) = (cover_mid(world), cover_mid(last));
    run(&ctx, &mut p, vec![Event::PointerMoved(from)]);
    run(&ctx, &mut p, vec![button(from, true)]);
    for k in 1..=6 {
        run(&ctx, &mut p, vec![Event::PointerMoved(from.lerp(to, k as f32 / 6.0))]);
    }
    run(&ctx, &mut p, vec![]);
    assert_eq!(p.genre_drag.names, vec!["World".to_string()]);
    assert!(p.genre_drag.target.is_none(), "the folder is no target");
    run(&ctx, &mut p, vec![button(to, false)]);
    run(&ctx, &mut p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
    run(&ctx, &mut p, vec![]);
    assert!(!p.genre_drag.dragging() && p.name_dialog.is_none() && p.page == Page::Genres);
    // dragged onto World it gives its songs that genre (the Merge dialog, World filled in)
    page(&ctx, &mut p);
    let (world, _) = card(&p, "World").unwrap();
    let (last, _) = card(&p, "Unknown Genre").unwrap();
    let (from, to) = (cover_mid(last), cover_mid(world));
    run(&ctx, &mut p, vec![Event::PointerMoved(from)]);
    run(&ctx, &mut p, vec![button(from, true)]);
    for k in 1..=6 {
        run(&ctx, &mut p, vec![Event::PointerMoved(from.lerp(to, k as f32 / 6.0))]);
    }
    run(&ctx, &mut p, vec![]);
    assert_eq!(p.genre_drag.names, vec!["Unknown Genre".to_string()]);
    assert_eq!(p.genre_drag.target.as_deref(), Some("World"));
    assert!(p.genre_drag.ghost.is_some(), "the folder follows the pointer");
    run(&ctx, &mut p, vec![button(to, false)]);
    run(&ctx, &mut p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
    run(&ctx, &mut p, vec![]);
    {
        let d = p.name_dialog.as_ref().expect("the Merge dialog");
        assert_eq!((d.choices.clone(), d.text.as_str()), (vec!["World".to_string()], "World"));
    }
    p.name_dialog = None; // (Cancel: no file is changed)
    run(&ctx, &mut p, vec![]);

    // a click opens its song
    page(&ctx, &mut p);
    let (last, _) = card(&p, "Unknown Genre").unwrap();
    click(&ctx, &mut p, cover_mid(last));
    assert_eq!(p.page, Page::Group("genres", "Unknown Genre".into()));
    let t = page(&ctx, &mut p);
    assert!(has(&t, "Songs without a genre") && has(&t, "Untitled Demo") && !has(&t, "Blue Hour"), "{:?}", names(&t));

    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn composers_26_folder_cards_in_japanese() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("ja");
    let tmp = std::env::temp_dir().join(format!("rhr-composers26-ja-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let mut p = player(&ctx, &tmp);
    let (composer, genre) = (i18n::tr("Songs without a composer"), i18n::tr("Songs without a genre"));
    assert_eq!((composer, genre), ("作曲者のない曲", "ジャンルのない曲"));

    for layout in ["List", "Tiles"] {
        p.set_library_layout(layout);
        open_from_library(&ctx, &mut p, i18n::tr("Composers"));
        assert_eq!(p.page, Page::Composers, "{layout}");
        let t = scroll_to(&ctx, &mut p, "Unknown Composer");
        let (last, folder) = card(&p, "Unknown Composer").unwrap();
        assert!(folder && p.group_cards.last().is_some_and(|c| c.0 == "Unknown Composer"), "{:?}", p.group_cards);
        assert!(under(&t, composer, last) && under(&t, "2曲", last), "{:?}", names(&t));
        assert!(!has(&t, "不明な作曲者"), "{:?}", names(&t));
    }
    // the page's search box finds it by its Japanese label
    p.set_page_text("作曲者のない");
    page(&ctx, &mut p);
    assert_eq!(p.group_cards.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["Unknown Composer"]);
    p.set_page_text("");
    let t = scroll_to(&ctx, &mut p, "Unknown Composer");
    let mid = cover_mid(card(&p, "Unknown Composer").unwrap().0);
    click(&ctx, &mut p, mid);
    assert_eq!(p.page, Page::Group("composers", "Unknown Composer".into()));
    let t2 = page(&ctx, &mut p);
    assert!(has(&t2, composer) && has(&t2, "2曲"), "{:?} (before: {:?})", names(&t2), names(&t));

    p.go(Page::Genres);
    let t = scroll_to(&ctx, &mut p, "Unknown Genre");
    let (last, folder) = card(&p, "Unknown Genre").unwrap();
    assert!(folder && under(&t, genre, last) && under(&t, "1曲", last), "{:?}", names(&t));
    assert!(!has(&t, "不明なジャンル"), "{:?}", names(&t));

    i18n::set_thread_language("en");
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 1u: Settings → Appearance → Theme lists "Mainstream" after Rose, and choosing it colours
/// the app at once (near-black page, black sidebar, green accent with black text on it);
/// the help text names it, in English and Japanese.
#[test]
fn theme_26_mainstream_chosen_in_settings_appearance() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-theme26-{}", std::process::id()));
    isolate(&tmp);
    let mut cfg = Settings::default();
    cfg.theme = "Light".into();
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run(&ctx, &mut p, vec![]);
    let choices = &p.scanner.choices["theme"];
    let rose = choices.iter().position(|c| c == "Rose").unwrap();
    assert_eq!(choices.get(rose + 1).map(String::as_str), Some("Mainstream"), "{choices:?}");
    assert_eq!(look::current(&ctx).bg, look::parse_hex("#ffffff"), "Light first");

    // Settings → Appearance: the Theme row's menu, then Mainstream in it
    p.go(Page::Settings);
    let t = page(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "Appearance").center());
    let t = page(&ctx, &mut p);
    let label = at(&t, "Theme");
    let current = t
        .iter()
        .find(|(s, r)| s == "Light" && r.left() > label.right() && (r.center().y - label.center().y).abs() < 14.0)
        .unwrap_or_else(|| panic!("no Light beside Theme: {:?}", names(&t)))
        .1;
    // (the menu's entry: a "Mainstream" that was not on the page before it opened, above or
    // below the row, wherever egui puts the menu)
    let before: Vec<Rect> = t.iter().filter(|(s, _)| s == "Mainstream").map(|(_, r)| *r).collect();
    click(&ctx, &mut p, current.center());
    let mut item = None;
    for _ in 0..4 {
        let t = run(&ctx, &mut p, vec![]);
        item = t.into_iter().find(|(s, r)| s == "Mainstream" && !before.contains(r)).map(|(_, r)| r);
        if item.is_some() {
            break;
        }
    }
    let item = item.expect("Mainstream in the Theme menu");
    click(&ctx, &mut p, item.center());
    // the Settings page applies its draft after a short pause
    let t0 = Instant::now();
    while p.scanner.cfg.theme != "Mainstream" {
        assert!(t0.elapsed() < Duration::from_secs(20), "the theme was not applied");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(30));
    }
    run(&ctx, &mut p, vec![]);
    run(&ctx, &mut p, vec![]);
    let pal = look::current(&ctx);
    assert_eq!(pal.bg, look::parse_hex("#121212"));
    assert_eq!(pal.sidebar, look::parse_hex("#000000"));
    assert_eq!(pal.lcd, look::parse_hex("#181818"));
    assert_eq!(pal.hover, look::parse_hex("#282828"));
    assert_eq!(pal.text, look::parse_hex("#ffffff"));
    assert_eq!(pal.secondary, look::parse_hex("#b3b3b3"));
    assert_eq!(pal.separator, look::parse_hex("#2a2a2a"));
    assert_eq!(pal.accent, look::parse_hex("#1ed760"));
    assert_eq!(pal.on_accent, look::parse_hex("#1d1d1f"), "black text on the green accent");
    assert!(pal.dark);
    assert_eq!(realhires::settings::load(None).theme, "Mainstream", "saved");
    let t = page(&ctx, &mut p);
    assert!(t.iter().any(|(s, r)| s == "Mainstream" && r.left() > label.right()), "shown as chosen: {:?}", names(&t));

    // the help text names it; in Japanese too, and the menu shows its Japanese name
    let help = Settings::field_info().into_iter().find(|f| f.name == "theme").unwrap().help;
    assert!(help.contains("Rose, Mainstream, Ethical, Skin Head)"), "{help}"); // (2.11: Ethical and Skin Head after it)
    i18n::set_thread_language("ja");
    assert!(i18n::tr_text(&help).contains("ローズ、メインストリーム、エシカル、スキンヘッド）"), "{}", i18n::tr_text(&help));
    let t = page(&ctx, &mut p);
    assert!(has(&t, "メインストリーム"), "{:?}", names(&t));
    i18n::set_thread_language("en");

    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
