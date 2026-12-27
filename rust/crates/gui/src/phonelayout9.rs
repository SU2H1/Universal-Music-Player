//! Issue #13 item 9 (the Android version's touch layout; the test, Rust app only), headlessly in
//! a window of a phone held upright (412 x 915 points, as most Android phones):
//!
//! * no sidebar and no playback bar; the app opens on Home, the first of the tabs at the foot
//!   (the user's default of 2026-12-13: Home, Song Map, EQ, Search), whose pages have no bar at
//!   the top but the profile picture beside their title (a tap opens Settings, which starts with
//!   the profile and Switch Profile…); a page opened from a tab has Back; the small player only
//!   while a song is loaded; a sideways swipe goes to the next tab;
//! * the tabs are the user's own (`Layout::phone_tabs`): Library and More open their pages; More
//!   shows what the Library page lacks (Settings, Quality Check), and a page chosen there closes it;
//! * Search opens the search page with its box, which finds a song;
//! * the small player shows the song playing, pauses it and opens the full-screen player;
//! * Android's back gesture (Key::BrowserBack) goes back;
//! * what the pages draw stays inside the phone's width;
//! * Choose a Folder chooses folders, and files to import (only the files of the right kind);
//! * a desktop-sized window keeps the theme's own layout;
//! * (APK 1.1) Properties… is the tag sheet over the song's cover (`the_tag_sheet_9`), and
//!   Settings → Appearance → Layout chooses the tabs at the foot (`the_tab_chooser_9`), and the
//!   Mainstream layout has its own tabs, pages and player (`the_mainstream_layout_9`);
//! * (APK 1.1, the user's report of 2026-12-14) an album's page starts its cover at the screen's
//!   top edge, under the status bar, with Back below the status bar, and the Log is a page over
//!   the whole screen whose entries wrap to the phone's width, with Back, its filter, Copy and
//!   Share Log… in view (`the_album_page_and_the_log_11`);
//! * (Android 1.3.0) the full-screen player's row of Previous, the song's waveform with Play and
//!   the two times, and Next (`the_waveform_seek_bar_13`).

use egui::{pos2, vec2, Event, Key, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 412.0;
const H: f32 = 915.0;

fn song(dir: &std::path::Path, n: usize, title: &str) -> String {
    song_tagged(dir, n, title, &[])
}

/// A song with more tags than `song()`'s ("genre=Jazz").
fn song_tagged(dir: &std::path::Path, n: usize, title: &str, more: &[&str]) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{n:02}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=3", 300 + 40 * n);
    let mut meta = vec![format!("title={title}"), "artist=Band".to_string(), "album=Album".to_string(), format!("track={}", n + 1)];
    meta.extend(more.iter().map(|m| m.to_string()));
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
    std::env::set_var(realhires::recap::RECAPS_ENV, tmp.join("recaps.json"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
}

type Texts = Vec<(String, Rect)>;

fn run_sized(ctx: &egui::Context, p: &mut Player, size: egui::Vec2, events: Vec<Event>) -> Texts {
    fn walk(shape: &egui::Shape, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    v
}

/// The texts of a frame as far as they are seen: each cut to its clip rect (a text box's long
/// text is cut at the box, so it never runs past the screen).
fn run_clipped(ctx: &egui::Context, p: &mut Player, size: egui::Vec2) -> Texts {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect().intersect(clip))),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut v));
    out.drop_without_applying_deltas();
    v
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Texts {
    run_sized(ctx, p, vec2(W, H), events)
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(120), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Texts {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

/// A tap: the finger comes down and goes up where it touched, then leaves the screen.
fn tap(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    run(ctx, p, vec![Event::PointerGone]);
    settle(ctx, p);
}

fn hit(p: &Player, key: &str) -> Pos2 {
    p.phone.hit(key).unwrap_or_else(|| panic!("{key} was not drawn: {:?}", p.phone.hits)).center()
}

fn shows(t: &Texts, s: &str) -> bool {
    t.iter().any(|(x, _)| x == s)
}

fn text_at(t: &Texts, s: &str) -> Pos2 {
    t.iter().rev().find(|(x, _)| x == s).unwrap_or_else(|| panic!("{s:?} is not shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>())).1.center()
}

/// The windows shown (egui's areas of the middle order, where windows live).
fn windows(ctx: &egui::Context) -> Vec<Rect> {
    ctx.memory(|m| {
        let mut v: Vec<Rect> =
            m.areas().visible_layer_ids().into_iter().filter(|l| l.order == egui::Order::Middle).filter_map(|l| m.area_rect(l.id)).collect();
        v.sort_by(|a, b| a.top().total_cmp(&b.top()));
        v
    })
}

/// Texts that run past the phone's left edge.
fn too_left(t: &Texts) -> Vec<String> {
    t.iter().filter(|(s, r)| !s.trim().is_empty() && r.left() < -1.0).map(|(s, r)| format!("{s:?} from x {}", r.left().round())).collect()
}

/// Texts that run past the phone's right edge.
fn too_wide(t: &Texts) -> Vec<String> {
    t.iter().filter(|(s, r)| !s.trim().is_empty() && r.right() > W + 1.0).map(|(s, r)| format!("{s:?} to x {}", r.right().round())).collect()
}

#[test]
fn the_phone_layout_9() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone9-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    let songs: Vec<String> = ["Alpha", "Bravo", "Charlie"].iter().enumerate().map(|(i, t)| song(&music, i, t)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 3 && !p.library_updating());

    // ---- the phone layout: no sidebar, no playback bar; Home first, the tabs at the foot
    let t = settle(&ctx, &mut p);
    assert!(p.layout_ui.sidebar_rect.is_none(), "no sidebar on a phone");
    assert_eq!(p.page, Page::Home, "the app opens on the first tab");
    assert_eq!(p.state.layout.phone_tabs, realhires::layout::PHONE_TABS_DEFAULT.map(String::from).to_vec());
    for key in ["profile", "home", "songmap", "eq", "search"] {
        hit(&p, key);
    }
    assert!(p.phone.hit("back").is_none() && p.phone.hit("mini").is_none(), "a tab's page has no Back, nothing plays: {:?}", p.phone.hits);
    assert!(shows(&t, "Home") && shows(&t, "Song Map") && shows(&t, "EQ") && !shows(&t, "Nothing playing"), "{:?}", t);
    assert!(hit(&p, "search").y > H - 70.0, "the tabs are at the foot");
    let (title, avatar) = (text_at(&t, "Home"), hit(&p, "profile"));
    assert!(avatar.x > W - 60.0 && (avatar.y - title.y).abs() < 20.0, "the profile picture beside the title: {avatar:?} {title:?}");
    // Home: ☰ opens the side drawer with the library's pages; a page chosen there closes it
    assert!(!shows(&t, "Albums"), "the library's pages are in the drawer: {t:?}");
    let at = hit(&p, "menu");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(p.phone.drawer && shows(&t, "Albums") && shows(&t, "Settings") && shows(&t, "Quality Check"), "{t:?}");
    let drawer = p.phone.hit("drawer").unwrap();
    assert!(drawer.left() <= 0.5 && drawer.width() < W - 40.0, "the drawer comes from the left: {drawer:?}");
    // a tap beside it closes it
    tap(&ctx, &mut p, pos2(W - 20.0, H / 2.0));
    assert!(!p.phone.drawer && p.page == Page::Home);
    let at = hit(&p, "menu");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    let at = text_at(&t, "Albums");
    tap(&ctx, &mut p, at);
    assert!(!p.phone.drawer && p.page == Page::Albums, "Home reaches the library's pages");
    p.go(Page::Home);
    settle(&ctx, &mut p);
    // the tabs: a tap opens one, a sideways swipe the next or the one before
    for (key, page) in [("eq", Page::Equalizer), ("songmap", Page::SongMap), ("home", Page::Home)] {
        let at = hit(&p, key);
        tap(&ctx, &mut p, at);
        assert_eq!(p.page, page, "the {key} tab");
    }
    let swipe = |ctx: &egui::Context, p: &mut Player, from: Pos2, to: Pos2| {
        run(ctx, p, vec![Event::PointerMoved(from)]);
        run(ctx, p, vec![Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
        for i in 1..=6 {
            run(ctx, p, vec![Event::PointerMoved(from + (to - from) * (i as f32 / 6.0))]);
        }
        run(ctx, p, vec![Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        run(ctx, p, vec![Event::PointerGone]);
        settle(ctx, p);
    };
    swipe(&ctx, &mut p, pos2(W - 60.0, 300.0), pos2(60.0, 310.0));
    assert_eq!(p.page, Page::SongMap, "a swipe to the left: the next tab");
    // (APK 1.2: a finger moving the Song Map sideways moves around the map, never to a tab)
    let map = *p.phone.no_swipe.first().expect("the Song Map takes sideways drags");
    let y = map.center().y.min(map.top() + 200.0);
    swipe(&ctx, &mut p, pos2(60.0, y), pos2(W - 60.0, y + 10.0));
    assert_eq!(p.page, Page::SongMap, "a swipe on the map moves the map");
    let y = map.top() - 16.0;
    assert!(y > 40.0, "room above the map: {map:?}");
    swipe(&ctx, &mut p, pos2(60.0, y), pos2(W - 60.0, y + 10.0));
    assert_eq!(p.page, Page::Home, "a swipe to the right: the tab before");
    // the profile picture opens Settings, whose list starts with the profile and Switch Profile…
    let at = hit(&p, "profile");
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Settings);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Profiles are off") && shows(&t, "Use Profiles…"), "{t:?}");
    hit(&p, "back");
    let at = hit(&p, "switch_profile");
    tap(&ctx, &mut p, at);
    assert!(p.phone.settings_tab && p.settings_group == crate::pages::settings_tab_of(crate::pages::PROFILES_GROUP), "Use Profiles… opens Settings → Profiles");
    p.phone.settings_tab = false;
    p.go(Page::Home);
    settle(&ctx, &mut p);

    // ---- tabs of the user's own: Home, Library, Search and More
    p.state.layout.phone_tabs = ["home", "library", "search", "more"].map(String::from).to_vec();
    settle(&ctx, &mut p);
    let at = hit(&p, "library");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    for key in ["home", "library", "search", "more"] {
        hit(&p, key);
    }
    assert!(!shows(&t, "EQ"), "{t:?}");

    // ---- the user's report of 2026-12-11: the status bar and the camera cut into the top.
    // Android's content rect becomes egui's safe area (`GuiApp::raw_input_hook()`), and the app
    // keeps inside it
    let (top, bottom) = (48.0, 24.0);
    let safe = |ctx: &egui::Context, p: &mut Player, m: egui::epaint::MarginF32| {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))),
            safe_area_insets: Some(egui::SafeAreaInsets(m)),
            ..Default::default()
        };
        let out = ctx.run_ui(raw, |ui| p.ui(ui));
        // what is seen of each text: its rect within its clip rect
        fn walk(shape: &egui::Shape, clip: Rect, out: &mut Texts) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect().intersect(clip))),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
                _ => {}
            }
        }
        let mut seen = vec![];
        out.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut seen));
        out.drop_without_applying_deltas();
        seen.retain(|(s, r)| !s.trim().is_empty() && r.is_positive());
        seen
    };
    safe(&ctx, &mut p, egui::epaint::MarginF32 { top, bottom, left: 0.0, right: 0.0 });
    settle(&ctx, &mut p);
    let t = safe(&ctx, &mut p, egui::epaint::MarginF32 { top, bottom, left: 0.0, right: 0.0 });
    assert!(shows(&t, "Library"), "{t:?}");
    let outside: Vec<&(String, Rect)> = t.iter().filter(|(_, r)| r.top() < top - 0.5 || r.bottom() > H - bottom + 0.5).collect();
    assert!(outside.is_empty(), "drawn under the status bar or the navigation bar: {outside:?}");
    for key in ["profile", "search", "more"] {
        let r = p.phone.hit(key).unwrap();
        assert!(r.top() >= top - 0.5 && r.bottom() <= H - bottom + 0.5, "{key} at {r:?}");
    }
    safe(&ctx, &mut p, egui::epaint::MarginF32::ZERO);
    settle(&ctx, &mut p);

    // ---- Library, and what it draws fits the phone
    let at = hit(&p, "library");
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Library);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Albums"), "{:?}", t);
    assert!(too_wide(&t).is_empty(), "Library runs past the phone's edge: {:?}", too_wide(&t));

    // ---- More: what the Library page lacks; a page chosen there closes it
    let at = hit(&p, "more");
    tap(&ctx, &mut p, at);
    assert!(p.phone.more);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Settings") && shows(&t, "Quality Check") && shows(&t, "New Playlist…"), "More reaches every page: {:?}", t);
    assert!(!shows(&t, "Albums"), "More does not list the Library page's entries again: {t:?}");
    let at = text_at(&t, "Settings");
    tap(&ctx, &mut p, at);
    assert!(!p.phone.more);
    assert_eq!(p.page, Page::Settings);
    p.go(Page::Albums);
    let t = settle(&ctx, &mut p);
    assert!(too_wide(&t).is_empty(), "Albums runs past the phone's edge: {:?}", too_wide(&t));

    // ---- Android's back gesture goes back (Settings keeps no place of its own on the way back)
    for pressed in [true, false] {
        run(&ctx, &mut p, vec![Event::Key { key: Key::BrowserBack, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    }
    settle(&ctx, &mut p);
    if p.page == Page::Settings {
        for pressed in [true, false] {
            run(&ctx, &mut p, vec![Event::Key { key: Key::BrowserBack, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
        }
        settle(&ctx, &mut p);
    }
    assert_eq!(p.page, Page::Library);

    // ---- Search: the page with its box and a card for every page (APK 1.2); a tap on the box
    // takes the keyboard, and the words find a song
    let at = hit(&p, "search");
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Search);
    settle(&ctx, &mut p);
    assert!(!ctx.memory(|m| m.has_focus(egui::Id::new("player-search"))), "the cards first, without the keyboard");
    assert!(p.phone.browse.first().is_some_and(|(n, _)| n == "Songs"), "{:?}", p.phone.browse);
    let at = hit(&p, "search_box");
    tap(&ctx, &mut p, at);
    assert!(ctx.memory(|m| m.has_focus(egui::Id::new("player-search"))), "the search box takes the keyboard");
    run(&ctx, &mut p, vec![Event::Text("Bravo".into())]);
    std::thread::sleep(Duration::from_millis(250));
    let t = settle(&ctx, &mut p);
    assert_eq!(p.search_query, "Bravo");
    assert!(t.iter().filter(|(s, _)| s == "Bravo").count() >= 2, "the box and the found song: {:?}", t);
    assert!(too_wide(&t).is_empty(), "Search runs past the phone's edge: {:?}", too_wide(&t));

    // ---- a phone's list of songs: a row per song; ⋮ opens its menu, a tap plays it
    let at = hit(&p, "library");
    tap(&ctx, &mut p, at);
    p.go(Page::AllSongs);
    settle(&ctx, &mut p);
    assert_eq!(p.phone.rows.len(), 3, "a row per song");
    assert!(p.phone.rows.iter().all(|(_, r, _)| r.height() >= 60.0 && r.width() > W - 40.0), "rows a finger can hit");
    let more = p.phone.rows[0].2.center();
    tap(&ctx, &mut p, more);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Play Next") && shows(&t, "Properties…"), "⋮ opens the song's menu: {:?}", t);
    assert!(p.now.is_none(), "⋮ does not play");
    for pressed in [true, false] {
        run(&ctx, &mut p, vec![Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    }
    settle(&ctx, &mut p);
    let (first, row, _) = p.phone.rows[1].clone();
    tap(&ctx, &mut p, row.center());
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(first), "a tap plays the song");
    p.toggle_play();
    settle(&ctx, &mut p);

    // ---- the small player: the song, Pause, and the full-screen player
    p.play_list(songs.clone(), None, "Songs");
    let t = settle(&ctx, &mut p);
    // (the user's mini player of 2026-12-13: the title over "artist - album", Previous, Play, Next)
    assert!(shows(&t, "Alpha") && shows(&t, "Band - Album"), "{:?}", t);
    for key in ["mini_previous", "mini_play", "mini_next"] {
        hit(&p, key);
    }
    assert!(p.is_playing());
    let at = hit(&p, "mini_play");
    tap(&ctx, &mut p, at);
    assert!(!p.is_playing(), "Pause in the small player");
    let at = hit(&p, "mini");
    tap(&ctx, &mut p, at);
    assert!(p.full_screen.is_some(), "a tap on the song opens the full-screen player");
    let t = settle(&ctx, &mut p);
    assert!(too_wide(&t).is_empty(), "the full-screen player runs past the phone's edge: {:?}", too_wide(&t));
    // the phone's full-screen player: every control of the playback bar, one part under the other
    // (the user's asks of 2026-12-13 and 14: a row of +, the sleep timer, the quality, Shuffle and
    // Repeat; Play On and the queue at the foot; Dislike and Like beside ⋯)
    let fs = p.full_screen.as_ref().unwrap().hits.clone();
    for b in ["exit", "add", "sleep", "quality", "shuffle", "repeat", "play_on", "up_next", "dislike", "like", "more"] {
        let r = fs.button(b).unwrap_or_else(|| panic!("{b} is not in the phone's full-screen player: {:?}", fs.buttons));
        assert!(r.left() >= 0.0 && r.right() <= W, "{b} at {r:?}");
    }
    let (cover, title, seek, transport) = (fs.cover.unwrap(), fs.title.unwrap(), fs.seek.unwrap(), fs.transport.unwrap());
    // (Android 1.3.0: the waveform with Play in its middle is the row of Previous, Play and Next)
    assert!(cover.bottom() < title.top() && title.bottom() < seek.top() && transport.contains_rect(seek), "{fs:?}");
    let b = |k: &str| fs.button(k).unwrap();
    let (add, sleep, quality, shuffle, repeat) = (b("add"), b("sleep"), b("quality"), b("shuffle"), b("repeat"));
    assert!(title.bottom() < add.top() && add.bottom() < seek.top(), "the row lies between the song and the position: {fs:?}");
    for r in [sleep, quality, shuffle, repeat] {
        assert!((r.center().y - add.center().y).abs() < 1.0, "one row: {r:?} beside + {add:?}");
    }
    // the user's words of 2026-12-14: "Why is audio quality pill not in-between the 4 buttons?"
    assert!(add.right() < sleep.left() && sleep.right() < quality.left() && quality.right() < shuffle.left() && shuffle.right() < repeat.left(), "+, the timer, the quality, Shuffle, Repeat: {fs:?}");
    assert!((quality.center().x - W / 2.0).abs() < 1.0, "the quality in the middle: {quality:?}");
    let (play_on, up_next) = (b("play_on"), b("up_next"));
    assert!(transport.bottom() < play_on.top() && (play_on.center().y - up_next.center().y).abs() < 1.0, "Play On and the queue at the foot");
    assert!(play_on.center().x < W / 4.0 && up_next.center().x > W * 0.75, "Play On at the left, the queue at the right");
    // the user's ask of 2026-12-14: "Add dislike next to like button"
    let (dislike, like, more) = (b("dislike"), b("like"), b("more"));
    assert!(dislike.right() <= like.left() && like.right() <= more.left() && (dislike.center().y - like.center().y).abs() < 1.0, "Dislike, Like, ⋯: {fs:?}");
    let first = songs[0].clone();
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(first.clone()));
    tap(&ctx, &mut p, dislike.center());
    assert!(p.state.is_disliked(&first) && !p.state.is_liked(&first), "Dislike dislikes the song");
    tap(&ctx, &mut p, like.center());
    assert!(p.state.is_liked(&first) && !p.state.is_disliked(&first), "Like takes the dislike back");
    tap(&ctx, &mut p, like.center());
    assert!(!p.state.is_liked(&first));
    // the user's report of 2026-12-11: Play / Pause in the middle of the screen
    let play = fs.button("play").expect("Play");
    assert!((play.center().x - W / 2.0).abs() < 1.0, "Play / Pause at {play:?}, not in the middle of {W}");
    tap(&ctx, &mut p, up_next.center());
    assert!(p.full_screen.as_ref().unwrap().hits.up_next_panel.is_some(), "Up Next is a page over the player");
    let close = p.phone.queue.hit("close").unwrap().center();
    tap(&ctx, &mut p, close);
    assert!(p.full_screen.as_ref().is_some_and(|f| !f.up_next), "⌄ takes it down");
    // ⋯ holds only what has no control of its own (the user's words of 2026-12-14: "If something is
    // already accessable via the UI, why also add it for the three dot button"), and on a phone
    // none of the computer's tools ("Bruh to cd etc is still implemented?")
    assert!(windows(&ctx).is_empty(), "no window is open yet: {:?}", windows(&ctx));
    let tabs = std::mem::replace(&mut p.state.layout.phone_tabs, realhires::layout::PHONE_TABS_DEFAULT.map(String::from).to_vec()); // (EQ is a tab)
    settle(&ctx, &mut p);
    tap(&ctx, &mut p, more.center());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Properties…") && shows(&t, "More"), "⋯ holds the song's options: {t:?}");
    // it pops out of ⋯ (the user's ask of 2026-12-14: "make it pop out like how the EQ design
    // is"), not as a sheet across the foot
    let menu = text_at(&t, "Properties…");
    assert!((menu.y - more.center().y).abs() < 400.0 && menu.x > W * 0.3, "⋯ pops out next to its button: {menu:?} {more:?}");
    for gone in ["Volume", "Lyrics", "Playback info", "Equalizer", "Play Next", "Add to Queue", "Like", "Dislike", "Go to the album", "Add to playlist", "Check its quality", "Convert…", "Burn to CD…"] {
        assert!(!shows(&t, gone), "⋯ holds {gone:?}, which has a control of its own or is a computer's tool: {t:?}");
    }
    tap(&ctx, &mut p, text_at(&t, "More"));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Mark as Instrumental") && shows(&t, "Properties…"), "More opens in place, in the same menu: {t:?}");
    assert!(!shows(&t, "More"), "More is replaced by what it holds: {t:?}");
    // no music video on a phone (the user's word of 2026-12-14: "remove music video related
    // stuff"; the volume is the phone's own buttons, so ⋯ has no slider either)
    assert!(!t.iter().any(|(s, _)| s.contains("Music Video")), "no music video on a phone: {t:?}");
    assert!(!t.iter().any(|(s, _)| s.starts_with("Convert") || s.starts_with("Burn") || s.starts_with("Check its quality")), "no computer's tools under More: {t:?}");
    egui::Popup::close_all(&ctx);
    settle(&ctx, &mut p);
    // with the Equalizer off the tabs, ⋯ leads to it
    p.state.layout.phone_tabs.retain(|t| t != "eq");
    tap(&ctx, &mut p, more.center());
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, text_at(&t, "Equalizer"));
    assert!(p.full_screen.is_none() && p.page == Page::Equalizer, "⋯ Equalizer opens the Equalizer page");
    p.state.layout.phone_tabs = tabs;
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    // Playback info (holding the quality, phonetouch9): a card over the dimmed player, not a
    // window (the user's words of 2026-12-14: "make it like a pop up in the picture"), with the
    // scores, the quality check and Copy under the path; its gear opens Settings → Playback, and
    // the desktop window never shows (the user's report of 2026-12-14: "What's this UI, why is
    // it on the bottom")
    p.open_info();
    let t = settle(&ctx, &mut p);
    let card = p.phone_info.card.expect("the Playback info card");
    assert!(card.left() >= 8.0 && card.right() <= W - 8.0 && card.top() > 0.0 && card.bottom() < H, "a card inside the screen: {card:?}");
    let names: Vec<&str> = p.phone_info.steps.iter().map(|(n, _)| *n).collect();
    assert_eq!(names.first(), Some(&"Track"), "{names:?}");
    assert_eq!(names.last(), Some(&"Output"), "{names:?}");
    assert!(names.contains(&"Decoder") && names.contains(&"DSP"), "{names:?}");
    let steps: Vec<Rect> = p.phone_info.steps.iter().map(|(_, r)| *r).collect();
    assert!(steps.windows(2).all(|w| w[0].bottom() < w[1].top() && (w[0].center().x - w[1].center().x).abs() < 1.0), "one stage under the other: {steps:?}");
    assert!(shows(&t, "Playback info") && shows(&t, "8 kHz"), "{t:?}");
    assert!(too_left(&t).is_empty() && too_wide(&t).is_empty(), "the card runs past the phone's edges: {:?} {:?}", too_left(&t), too_wide(&t));
    // a tap beside the card closes it
    tap(&ctx, &mut p, pos2(W / 2.0, 12.0));
    assert!(p.info.is_none(), "a tap outside the card closes it");
    p.open_info();
    let t = settle(&ctx, &mut p);
    assert!(!shows(&t, "Signal path") && !shows(&t, "DSP Manager…") && !shows(&t, "Output format"), "no desktop window on a phone, only the card: {t:?}");
    assert_eq!(p.phone_info.scores.len(), 2, "the fidelity and DSP scores");
    assert!(shows(&t, "Fidelity"), "{t:?}");
    let card = p.phone_info.card.unwrap();
    let copy = p.phone_info.copy.expect("Copy");
    assert!(card.contains_rect(copy), "Copy inside the card: {copy:?} {card:?}");
    tap(&ctx, &mut p, copy.center());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Copied") && p.info.is_some(), "Copy says Copied and keeps the card: {t:?}");
    // the card scrolls to the DSP score and the quality check (a finger drags it once egui
    // has seen a touch screen, as Android tells it in the first frame)
    run(&ctx, &mut p, vec![crate::phone::touch_screen_event()]);
    drag(&ctx, &mut p, pos2(W / 2.0, card.bottom() - 90.0), pos2(W / 2.0, card.top() + 60.0));
    drag(&ctx, &mut p, pos2(W / 2.0, card.bottom() - 90.0), pos2(W / 2.0, card.top() + 60.0));
    let t = settle(&ctx, &mut p);
    assert!(p.info.is_some() && shows(&t, "DSP score") && shows(&t, "Quality check"), "{t:?}");
    let gear = p.phone_info.gear.expect("the card's gear");
    tap(&ctx, &mut p, gear.center());
    let t = settle(&ctx, &mut p);
    assert!(p.info.is_none() && p.full_screen.is_none() && windows(&ctx).is_empty(), "the gear leaves the player for Settings");
    assert!(p.page == Page::Settings && p.phone.settings_tab && p.settings_group == crate::pages::settings_tab_of("Playback"), "the gear opens Settings → Playback");
    assert!(shows(&t, "DSP Manager…"), "Settings → Playback has DSP Manager…: {t:?}");
    p.go_back();
    p.toggle_full_screen();
    settle(&ctx, &mut p);

    // ---- held sideways (the user's ask of 2026-12-13: portrait and landscape): still the phone's
    // full-screen player, with the cover on the left and the song, the transport and the buttons
    // in a column on its right, nothing past the screen's edges
    p.full_screen.as_mut().unwrap().up_next = false;
    let land = vec2(H, W);
    for _ in 0..5 {
        run_sized(&ctx, &mut p, land, vec![]);
    }
    let t = run_sized(&ctx, &mut p, land, vec![]);
    assert!(crate::phone::is_phone(&ctx), "a phone held sideways keeps the phone layout");
    let side = p.full_screen.as_ref().unwrap().hits.clone();
    let (cover, title, seek, transport) =
        (side.cover.expect("the cover is shown sideways"), side.title.unwrap(), side.seek.unwrap(), side.transport.unwrap());
    assert!(cover.right() <= title.left() && cover.right() <= seek.left() && cover.right() <= transport.left(), "the cover is not left of the rest: {side:?}");
    assert!(cover.top() >= 0.0 && cover.bottom() <= W && cover.width() >= W * 0.7, "the cover at {cover:?} does not fill the screen's height");
    assert!(title.bottom() < seek.top() && transport.contains_rect(seek), "{side:?}");
    for b in ["exit", "add", "sleep", "quality", "shuffle", "repeat", "play_on", "up_next", "dislike", "like", "more", "play"] {
        let r = side.button(b).unwrap_or_else(|| panic!("{b} is not in the sideways full-screen player"));
        assert!(r.left() >= 0.0 && r.right() <= H && r.top() >= 0.0 && r.bottom() <= W, "{b} at {r:?}");
        assert!(!r.intersects(cover), "{b} at {r:?} lies on the cover {cover:?}");
    }
    let off: Vec<&(String, Rect)> = t.iter().filter(|(_, r)| r.left() < -1.0 || r.right() > H + 1.0 || r.bottom() > W + 1.0).collect();
    assert!(off.is_empty(), "texts past the sideways screen's edges: {off:?}");
    // and the pages, sideways, keep the phone's bars and stay inside the screen
    p.leave_full_screen();
    for page in [Page::AllSongs, Page::Albums, Page::Settings] {
        p.go(page.clone());
        for _ in 0..4 {
            run_sized(&ctx, &mut p, land, vec![]);
        }
        let t = run_sized(&ctx, &mut p, land, vec![]);
        for key in ["back", "mini", "library", "more"] {
            let r = p.phone.hit(key).unwrap_or_else(|| panic!("{page:?} sideways has no {key}"));
            assert!(r.left() >= 0.0 && r.right() <= H + 0.5 && r.bottom() <= W + 0.5, "{page:?} sideways: {key} at {r:?}");
        }
        let off: Vec<&(String, Rect)> = t.iter().filter(|(_, r)| r.left() < -1.0 || r.right() > H + 1.0).collect();
        assert!(off.is_empty(), "{page:?} sideways: texts past the screen's edges: {off:?}");
    }
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    tap(&ctx, &mut p, fs.button("exit").unwrap().center());
    assert!(p.full_screen.is_none(), "⌄ leaves the full-screen player");

    // ---- Choose a Folder (Android's Add Folder…): the places, a subfolder, Up, Use This Folder
    let other = tmp.join("More Music");
    std::fs::create_dir_all(other.join("Live")).unwrap();
    std::fs::create_dir_all(tmp.join(".hidden")).unwrap();
    std::env::set_var("REALHIRES_FOLDER_ROOTS", &tmp);
    p.open_folder_browser(crate::folderbrowse::Purpose::LibraryFolder);
    settle(&ctx, &mut p);
    let b = |p: &Player, key: &str| -> Pos2 {
        let b = p.folder_browser.as_ref().expect("Choose a Folder is open");
        b.hits.iter().find(|(k, _)| k == key).map(|(_, r)| r.center()).unwrap_or_else(|| panic!("{key}: {:?}", b.hits))
    };
    assert_eq!(p.folder_browser.as_ref().unwrap().dir, tmp);
    assert!(!p.folder_browser.as_ref().unwrap().subfolders.iter().any(|f| f.starts_with('.')), "no hidden folders");
    let at = b(&p, "dir:More Music");
    tap(&ctx, &mut p, at);
    assert_eq!(p.folder_browser.as_ref().unwrap().dir, other);
    assert_eq!(p.folder_browser.as_ref().unwrap().subfolders, vec!["Live".to_string()]);
    let at = b(&p, "up");
    tap(&ctx, &mut p, at);
    assert_eq!(p.folder_browser.as_ref().unwrap().dir, tmp);
    let at = b(&p, "dir:More Music");
    tap(&ctx, &mut p, at);
    let at = b(&p, "use");
    tap(&ctx, &mut p, at);
    assert!(p.folder_browser.is_none());
    run_until(&ctx, &mut p, "the new library folder", |p| p.scanner.cfg.library_folders.iter().any(|f| f.ends_with("More Music")));

    // ---- a file to import is chosen in the same window, which then lists the folder's files of
    // that kind and has no Use This Folder (a tap takes the file): Import tab… of Settings
    let mut pocket = realhires::smarttabs::Tab::new("Pocket");
    pocket.rules = vec![realhires::smarttabs::new_rule("liked")];
    realhires::smarttabs::export_tab(&pocket, &other.join("Pocket.json")).unwrap();
    std::fs::write(other.join("notes.txt"), "not a tab").unwrap();
    p.import_tab_dialog();
    settle(&ctx, &mut p);
    let at = b(&p, "dir:More Music");
    tap(&ctx, &mut p, at);
    {
        let fb = p.folder_browser.as_ref().expect("the window for a file");
        assert_eq!(fb.files, vec!["Pocket.json".to_string()], "only tab files are listed");
        assert!(!fb.hits.iter().any(|(k, _)| k == "use"), "{:?}", fb.hits);
    }
    let at = b(&p, "file:Pocket.json");
    tap(&ctx, &mut p, at);
    assert!(p.folder_browser.is_none());
    assert_eq!(p.page, Page::Tab("Pocket".into()), "the tab was imported and its page opened");
    // a button's own file (as Import theme… and the pictures): the file goes back to the button
    let mut night = realhires::themes::builtin("Midnight").unwrap();
    night.name = "Pocket Night".into();
    std::fs::write(other.join("Pocket Night.json"), realhires::themes::export_theme(&night)).unwrap();
    assert!(crate::folderbrowse::file(&ctx, true, "theme-import", "Import theme…", &["json"], || panic!("no system dialog")).is_none());
    settle(&ctx, &mut p);
    assert_eq!(p.folder_browser.as_ref().map(|b| b.purpose), Some(crate::folderbrowse::Purpose::For("theme-import")));
    let at = b(&p, "dir:More Music");
    tap(&ctx, &mut p, at);
    assert_eq!(p.folder_browser.as_ref().unwrap().files, vec!["Pocket Night.json".to_string(), "Pocket.json".to_string()]);
    let at = b(&p, "file:Pocket Night.json");
    tap(&ctx, &mut p, at);
    assert!(p.folder_browser.is_none());
    let chosen = crate::folderbrowse::file(&ctx, false, "theme-import", "", &[], || None);
    assert_eq!(chosen, Some(other.join("Pocket Night.json")));

    // ---- Settings on a phone: its tabs as rows, a tab over the whole width, Back to the list
    p.go(Page::Settings);
    let t = settle(&ctx, &mut p);
    assert!(!p.phone.settings_tab);
    assert_eq!(p.phone.setting_rows.len(), crate::pages::SETTINGS_TABS.len(), "a row per tab: {:?}", p.phone.setting_rows);
    assert!(p.phone.setting_rows.iter().all(|(_, r)| r.height() >= 44.0 && r.width() > W - 40.0), "rows a finger can hit");
    assert!(shows(&t, "Profiles are off") && too_wide(&t).is_empty(), "{:?}", too_wide(&t));
    let at = p.phone.setting_rows.iter().find(|(g, _)| g == "Library").unwrap().1.center();
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(p.phone.settings_tab && shows(&t, "Library folders") && shows(&t, "Add folder…"), "{:?}", t);
    assert!(too_wide(&t).is_empty(), "the Library tab runs past the phone's edge: {:?}", too_wide(&t));
    // Add folder… of the tab opens Choose a Folder, and the folder chosen there joins the list
    let at = text_at(&t, "Add folder…");
    tap(&ctx, &mut p, at);
    settle(&ctx, &mut p);
    assert_eq!(p.folder_browser.as_ref().map(|b| b.purpose), Some(crate::folderbrowse::Purpose::For("library_folders")));
    for key in ["dir:More Music", "dir:Live", "use"] {
        let at = b(&p, key);
        tap(&ctx, &mut p, at);
    }
    assert!(p.folder_browser.is_none());
    run_until(&ctx, &mut p, "the folder of Settings", |p| p.scanner.cfg.library_folders.iter().any(|f| f.ends_with("Live")));
    // APK 1.2 (the user's screenshot of 2026-12-14): the buttons as rows, without the desktop's
    // CD ripper and tabs folder, and a switch at the right of each setting that is on or off
    let t = run_clipped(&ctx, &mut p, vec2(W, 5000.0));
    for gone in ["Rip an Audio CD…", "Import tab…", "Open tabs folder"] {
        assert!(!shows(&t, gone), "{gone} belongs to the desktop");
    }
    assert!(!t.iter().any(|(s, _)| s.starts_with("Tab files (.json)")), "{:?}", t);
    let rows = ["Update the library now", "Scan library", "Clear the play history…", "Export My Data…"];
    assert!(rows.iter().all(|r| shows(&t, r)), "{:?}", t);
    let left = |s: &str| t.iter().find(|(x, _)| x == s).map(|(_, r)| r.left()).unwrap();
    // (a glyph's own side bearing moves its text by a point)
    assert!(rows.iter().all(|r| (left(r) - left(rows[0])).abs() < 3.0), "one under the other at the left: {:?}", rows.map(|r| t.iter().filter(|(x, _)| x == r).map(|(_, b)| *b).collect::<Vec<_>>()));
    let y = text_at(&t, "Analyse moods and tempo").y;
    assert!(text_at(&t, "Update the library now").y < y);
    settle(&ctx, &mut p);
    let before = p.settings_draft().analyse_moods;
    let mut seen = settle(&ctx, &mut p);
    for _ in 0..40 {
        if seen.iter().any(|(s, r)| s == "Analyse moods and tempo" && r.bottom() < H - 200.0) {
            break;
        }
        // the tab scrolled up to the switch
        let over = pos2(W / 2.0, H / 2.0);
        run(&ctx, &mut p, vec![Event::PointerMoved(over)]);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Default::default(),
        };
        run(&ctx, &mut p, vec![wheel]);
        for _ in 0..20 {
            run(&ctx, &mut p, vec![]);
        }
        seen = settle(&ctx, &mut p);
    }
    let at = text_at(&seen, "Analyse moods and tempo");
    tap(&ctx, &mut p, pos2(W - 40.0, at.y));
    assert_eq!(p.settings_draft().analyse_moods, !before, "a tap at the row's switch flips the setting");
    let at = hit(&p, "back");
    tap(&ctx, &mut p, at);
    settle(&ctx, &mut p);
    assert!(!p.phone.settings_tab && p.page == Page::Settings, "Back returns to the list of tabs");
    // every tab fits the phone's width (the screenshots of 2026-12-14: Playback's buttons, its
    // shuffle choices and the location note ran off the edge); a tall screen shows all of it
    for (i, (g, _)) in crate::pages::SETTINGS_TABS.iter().enumerate() {
        p.settings_group = i;
        p.phone.settings_tab = true;
        let mut t = Vec::new();
        for _ in 0..5 {
            t = run_clipped(&ctx, &mut p, vec2(W, 5000.0));
        }
        assert!(too_wide(&t).is_empty(), "the {g} tab runs past the phone's edge: {:?}", too_wide(&t));
    }
    p.phone.settings_tab = false;
    settle(&ctx, &mut p);
    std::env::remove_var("REALHIRES_FOLDER_ROOTS");
    // APK 1.2 ("Add debug mode in option"): Settings → Log → Debug mode, a switch, makes the log
    // record more
    let at = p.phone.setting_rows.iter().find(|(g, _)| g == "Log").expect("a Log tab").1.center();
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    let at = text_at(&t, "Debug mode");
    tap(&ctx, &mut p, pos2(W - 40.0, at.y));
    run_until(&ctx, &mut p, "Debug mode on", |p| p.scanner.cfg.debug_log);
    assert!(realhires::applog::debug_on());
    tap(&ctx, &mut p, pos2(W - 40.0, at.y));
    run_until(&ctx, &mut p, "Debug mode off", |p| !p.scanner.cfg.debug_log);
    assert!(!realhires::applog::debug_on());
    p.phone.settings_tab = false;
    settle(&ctx, &mut p);

    // ---- without access to the phone's storage (Android's "All files access"), a card asks for it
    let gate = tmp.join("access-granted");
    let file = |end: &str| std::path::PathBuf::from(format!("{}{end}", gate.display()));
    std::env::set_var("REALHIRES_PHONE_ACCESS", &gate);
    // (Android takes the app down when access is taken back, so it starts unknown again)
    p.phone.access = None;
    p.phone.access_asked = None;
    let t = settle(&ctx, &mut p);
    assert_eq!(p.phone.access.map(|a| (a.read, a.write)), Some((false, false)));
    assert!(shows(&t, "Let the app reach your music") && shows(&t, "Allow Access…") && shows(&t, "Not Now"), "{:?}", t);
    // Android's settings do not open: the card says so and how to get there by hand
    std::fs::write(file("-fails"), b"").unwrap();
    let at = hit(&p, "allow_access");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(p.phone.access_error.is_some());
    assert!(t.iter().any(|(s, _)| s.starts_with("Android did not open its settings")), "{:?}", t);
    std::fs::remove_file(file("-fails")).unwrap();
    // reading given ("Music and audio", or the storage permission): the songs come in, and the
    // card asks only for saving beside them
    std::fs::write(file("-read"), b"").unwrap();
    p.phone.access_asked = None;
    let t = settle(&ctx, &mut p);
    assert_eq!(p.phone.access.map(|a| (a.read, a.write)), Some((true, false)));
    assert!(p.phone.access_error.is_none(), "the old failure goes when the access changes");
    // a library folder that refused its data while the app could not write (the 1.1 log's
    // EPERM before "All files access") is written again once it may (APK 1.2)
    let root = p.scanner.cfg.library_folders[0].clone();
    p.libdata.read_only.insert(root.clone(), "Operation not permitted (os error 1)".into());
    settle(&ctx, &mut p);
    assert!(shows(&t, "Let the app save beside your songs") && !shows(&t, "Let the app reach your music"), "{:?}", t);
    // Not Now hides it until the next start
    let at = hit(&p, "access_later");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(p.phone.access_later && !shows(&t, "Let the app save beside your songs"), "{:?}", t);
    p.phone.access_later = false;
    std::fs::write(&gate, b"").unwrap();
    p.phone.access_asked = None;
    let t = settle(&ctx, &mut p);
    assert_eq!(p.phone.access.map(|a| (a.read, a.write)), Some((true, true)));
    assert!(!shows(&t, "Let the app reach your music") && !shows(&t, "Let the app save beside your songs"), "the card goes once access is given");
    run_until(&ctx, &mut p, "the read-only folder tried again", |p| p.libdata.read_only.is_empty());
    std::env::remove_var("REALHIRES_PHONE_ACCESS");

    // ---- a desktop-sized window keeps the theme's layout
    for _ in 0..4 {
        run_sized(&ctx, &mut p, vec2(1024.0, 768.0), vec![]);
    }
    assert!(p.layout_ui.sidebar_rect.is_some(), "the sidebar is back in a wide window");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The textured rectangles of a frame (the covers painted).
fn pictures(ctx: &egui::Context, p: &mut Player) -> Vec<Rect> {
    fn walk(shape: &egui::Shape, out: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Rect(r) if r.fill_texture_id() != egui::TextureId::default() => out.push(r.rect),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    v
}

/// Every shape a frame paints, the nested ones taken out of their lists.
fn shapes(ctx: &egui::Context, p: &mut Player) -> Vec<egui::Shape> {
    fn walk(shape: &egui::Shape, out: &mut Vec<egui::Shape>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            s => out.push(s.clone()),
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    v
}

/// The user's asks of 2026-12-14 ("I want the jacket to be seamless like these not a square
/// image", "Have whatever you have right now as a option but what I'm proposing should be
/// default"): held upright, the full-screen player's cover fills the top of the screen from edge
/// to edge, from the very top, and fades into the cover's colour above the song; the square in the
/// middle still takes the taps; Settings → Appearance → Layout → Full-screen cover on a phone →
/// Square brings back the square jacket on the theme's background.
#[test]
fn the_cover_across_the_screen_9() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone9-cover-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    let songs: Vec<String> = ["Alpha", "Bravo"].iter().enumerate().map(|(i, t)| song(&music, i, t)).collect();
    // the album's cover: a red folder image
    let made = Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=0xc81e28:s=64x64", "-frames:v", "1"])
        .arg(music.join("cover.png"))
        .status()
        .unwrap();
    assert!(made.success());
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && !p.library_updating());
    assert_eq!(p.state.layout.phone_cover, "across", "the cover across the screen is the default");
    p.play_list(songs.clone(), None, "Songs");
    p.toggle_full_screen();
    run_until(&ctx, &mut p, "the cover across the screen", |p| p.full_screen.as_ref().is_some_and(|f| f.hits.seamless.is_some()));
    settle(&ctx, &mut p);
    let fs = p.full_screen.as_ref().unwrap().hits.clone();
    let (across, square, title) = (fs.seamless.unwrap(), fs.cover.unwrap(), fs.title.unwrap());
    assert!(across.left() <= 0.0 && across.right() >= W && across.top() <= 0.0, "the cover does not fill the top from edge to edge: {across:?}");
    assert!(across.bottom() > square.center().y && across.bottom() < title.top(), "the cover fades out above the song: {across:?} {title:?}");
    // Android 1.3.1 (the user's report of 2026-12-15, "A lot of dead space on top, and since it's
    // squeezed in, use the space"): the song starts right under the picture (it began 94 points
    // lower, under an empty band), and that room went to the gaps between the rows under it
    assert!(title.top() - across.bottom() < 16.0, "an empty band between the picture and the song: {across:?} {title:?}");
    let b = |k: &str| fs.button(k).unwrap_or_else(|| panic!("no {k}: {:?}", fs.buttons));
    let (add, play_on, wave) = (b("add"), b("play_on"), fs.transport.unwrap());
    assert!(add.top() - title.bottom() > 40.0, "the song and the row of +: {title:?} {add:?}");
    assert!(wave.top() - add.bottom() > 40.0 && play_on.top() - wave.bottom() > 40.0, "the rows spread out: {add:?} {wave:?} {play_on:?}");
    assert!(play_on.bottom() <= H && wave.top() > across.bottom(), "{wave:?} {play_on:?}");
    let shown = pictures(&ctx, &mut p);
    assert!(shown.iter().any(|r| (r.min - across.min).length() < 0.5 && (r.max - across.max).length() < 0.5), "the cover is not painted across the screen: {shown:?}");
    assert!(!shown.contains(&square), "the square jacket is painted over the cover: {shown:?}");
    assert!(p.covers.colour(&p.lib.tracks[0].song().album_key()).is_some(), "the cover's colour is known");
    // ---- Android 1.3.0 (the user's report of 2026-12-15, "Weird artifact during rotation of
    // jacket"): while the jacket turns over the cover across the screen, the player's colour
    // under the cover's place begins at its foot (it began at the screen's top, so the turn's
    // fade ended on a darker colour: a hard edge across the screen), and the back's picture
    // stays across the screen while its songs fade in after the turn (it was left out then)
    let key = p.lib.tracks[0].song().album_key();
    run_until(&ctx, &mut p, "the back of the cover", |p| p.jacket.ready(&key));
    struct Animation;
    impl Drop for Animation {
        fn drop(&mut self) {
            std::env::set_var(realhires::jacket::NO_ANIMATION_ENV, "1");
        }
    }
    let animation = Animation;
    std::env::set_var(realhires::jacket::NO_ANIMATION_ENV, "0"); // (the songs fade in)
    // (where the colours' gradient down to the screen's foot begins)
    let colours_from = |shapes: &[egui::Shape]| -> Vec<f32> {
        shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Mesh(m)
                    if m.texture_id == egui::TextureId::default()
                        && m.vertices.len() == 4
                        && m.vertices[0].pos.x <= 0.5
                        && m.vertices[1].pos.x >= W - 0.5
                        && (m.vertices[3].pos.y - H).abs() < 0.5 =>
                {
                    Some(m.vertices[0].pos.y)
                }
                _ => None,
            })
            .collect()
    };
    for at in [0.25, 0.5, 0.9] {
        p.jacket.hold_turn(false, at);
        let s = shapes(&ctx, &mut p);
        assert_eq!(p.jacket.shows, "turn", "the jacket turns");
        let from = colours_from(&s);
        assert!(!from.is_empty() && from.iter().all(|y| (y - across.bottom()).abs() < 0.5), "at {at} the colours begin at {from:?}, not at the cover's foot {}", across.bottom());
    }
    p.np_songs = true;
    p.jacket.hold_fade(true);
    let back = p.jacket.back_texture(&key).expect("the back's picture").id();
    let s = shapes(&ctx, &mut p);
    assert!(p.jacket.turning() && p.jacket.shows == "songs", "the songs fade in");
    let backs: Vec<Rect> = s.iter().filter_map(|s| match s { egui::Shape::Rect(r) if r.fill_texture_id() == back => Some(r.rect), _ => None }).collect();
    assert!(
        backs.iter().any(|r| (r.min - across.min).length() < 0.5 && (r.max - across.max).length() < 0.5),
        "the back's picture is not across the screen while its songs fade in: {backs:?}"
    );
    assert_eq!(colours_from(&s).len(), 1);
    p.jacket.hold_fade(false);
    drop(animation);
    settle(&ctx, &mut p);
    // Android 1.3.1 (the user's report of 2026-12-15, "Responsiveness of pressing song behind
    // song is slow"): one tap on a song on the jacket's back plays it (it took a double tap)
    let rows = p.np_hits.album_songs.clone();
    let bravo = rows.iter().find(|r| r.1 == songs[1]).unwrap_or_else(|| panic!("Bravo on the back: {rows:?}")).0;
    tap(&ctx, &mut p, bravo.center());
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(songs[1].clone()), "one tap plays the song");
    assert!(p.np_songs, "the back stays");
    p.np_songs = false;
    settle(&ctx, &mut p);
    // the square still takes a tap: the album's page
    tap(&ctx, &mut p, square.center());
    assert!(p.full_screen.is_none() && matches!(p.page, Page::Album(_)), "a tap on the cover opens its album");
    // ---- the square jacket, chosen in the layout
    p.change_layout("phone_cover", realhires::json::Value::Str("square".into()));
    assert!(p.state.layout.square_cover() && playerstate::load(None).layout.square_cover(), "the choice is kept");
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let fs = p.full_screen.as_ref().unwrap().hits.clone();
    assert!(fs.seamless.is_none(), "the cover is still across the screen: {fs:?}");
    let shown = pictures(&ctx, &mut p);
    assert!(shown.contains(&fs.cover.unwrap()), "the square jacket is not painted: {shown:?} {:?}", fs.cover);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A finger pressed at `from`, moved to `to` in steps, and lifted there.
fn drag(ctx: &egui::Context, p: &mut Player, from: Pos2, to: Pos2) {
    run(ctx, p, vec![Event::PointerMoved(from)]);
    run(ctx, p, vec![Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
    for i in 1..=8 {
        run(ctx, p, vec![Event::PointerMoved(from + (to - from) * (i as f32 / 8.0))]);
    }
    run(ctx, p, vec![Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerGone]);
    settle(ctx, p);
}

/// The user's ask of 2026-12-13 ("EQ should look similar to this, allow to rename, export,
/// import eq edit lock etc", another app's equalizer as a layout idea only): the EQ tab on a
/// phone is a switch of Graphic and Parametric, the bands as tall sliders (and on Parametric
/// cards with Q and frequency knobs), the response curve, the output line, and On, the preset,
/// the lock and ⋮ (Save as preset…, Rename…, Delete…, Import…, Export…, Reset to Flat, the lock);
/// all of it inside the phone's width; a locked equalizer does not move.
#[test]
fn the_equalizer_tab_9() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone9-eq-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    song(&music, 0, "Alpha");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 1 && !p.library_updating());
    settle(&ctx, &mut p);
    let at = hit(&p, "eq");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Equalizer, "the EQ tab opens the equalizer");
    assert!(too_wide(&t).is_empty() && too_left(&t).is_empty(), "the equalizer runs past the phone's edges: {:?} {:?}", too_wide(&t), too_left(&t));
    let mut keys = vec!["eq_tab_graphic", "eq_tab_parametric", "eq_preamp", "eq_curve", "eq_on", "eq_preset", "eq_lock", "eq_more"];
    let bands: Vec<String> = (0..10).map(|i| format!("eq_band_{i}")).collect();
    keys.extend(bands.iter().map(String::as_str));
    for key in &keys {
        let r = p.phone.hit(key).unwrap_or_else(|| panic!("{key} is not on the EQ tab: {:?}", p.phone.hits));
        assert!(r.left() >= -0.5 && r.right() <= W + 0.5 && r.bottom() <= H, "{key} at {r:?} is off the screen");
    }
    assert!(shows(&t, "Graphic") && shows(&t, "Parametric") && shows(&t, "Pre-amp") && shows(&t, "32"), "{t:?}");
    // a finger going up a band's slider raises it
    let band = p.phone.hit("eq_band_0").unwrap();
    drag(&ctx, &mut p, band.center(), band.center() - vec2(0.0, 60.0));
    let raised = p.state.eq.gains[0];
    assert!(raised >= 4.0, "the 32 Hz band went to {raised} dB");
    assert_ne!(p.state.eq.preset, "Flat", "the preset follows the bands");
    // locked, nothing moves; unlocked, it moves again
    let at = hit(&p, "eq_lock");
    tap(&ctx, &mut p, at);
    assert!(p.state.eq_locked && playerstate::load(None).eq_locked, "the lock is kept");
    let band = p.phone.hit("eq_band_1").unwrap();
    drag(&ctx, &mut p, band.center(), band.center() - vec2(0.0, 60.0));
    assert_eq!(p.state.eq.gains[1], 0.0, "a locked band moved");
    let at = hit(&p, "eq_lock");
    tap(&ctx, &mut p, at);
    assert!(!p.state.eq_locked);
    // ⋮: the presets' and the equalizer's own actions; Reset to Flat
    let at = hit(&p, "eq_more");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    for s in ["Save as preset…", "Rename…", "Delete…", "Import…", "Export…", "Prevent clipping", "Reset to Flat", "Lock the equalizer"] {
        assert!(shows(&t, s), "⋮ has no {s}: {t:?}");
    }
    // (APK 1.2: rows popping out as the phone's other menus do; a setting's row stays open)
    let clipping = p.state.eq.prevent_clipping;
    tap(&ctx, &mut p, text_at(&t, "Prevent clipping"));
    let t = settle(&ctx, &mut p);
    assert_ne!(p.state.eq.prevent_clipping, clipping, "Prevent clipping");
    assert!(shows(&t, "Reset to Flat"), "the menu closed after Prevent clipping: {t:?}");
    tap(&ctx, &mut p, text_at(&t, "Reset to Flat"));
    assert_eq!(p.state.eq.gains, [0.0; 10], "Reset to Flat");
    let t = settle(&ctx, &mut p);
    assert!(!shows(&t, "Export…") && !egui::Popup::is_any_open(&ctx), "the menu stays open after Reset to Flat");
    // the preset pill lists the presets
    let at = hit(&p, "eq_preset");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Vocal") && shows(&t, "Pop"), "the presets: {t:?}");
    tap(&ctx, &mut p, text_at(&t, "Vocal"));
    assert_eq!(p.state.eq.preset, "Vocal");
    assert_ne!(p.state.eq.gains, [0.0; 10], "Vocal's bands");
    // Parametric: band cards with their knobs, inside the screen
    let at = hit(&p, "eq_tab_parametric");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert_eq!(p.eq_tab, 1, "Parametric");
    // (the cards run on past the screen's right edge, clipped, and move sideways under a finger)
    assert!(shows(&t, "Gain") && t.iter().any(|(s, _)| s.starts_with("Q ")) && too_left(&t).is_empty(), "{t:?}");
    let first = p.phone.hit("eq_band_0").expect("the first band's card");
    assert!(first.left() >= 0.0, "{first:?}");
    // APK 1.2: every band is there from the start, flat (the user's word of 2026-12-14)
    let freqs: Vec<f64> = p.state.eq.bands.iter().map(|b| b.freq).collect();
    assert_eq!(freqs, realhires::eq::GRAPHIC_FREQS.to_vec(), "ten bands an octave apart");
    assert!(p.state.eq.bands.iter().all(|b| b.gain == 0.0 && b.on) && p.phone.hit("eq_add_band").is_none(), "{:?}", p.state.eq.bands);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// APK 1.1, the user's ask of 2026-12-13 ("Be able to edit tags like this", another app's tag
/// editor as a layout idea only): on a phone, Properties… is the tag sheet over the song's cover,
/// "Edit Tags" and ⋯ at its top, the song's file and format under it, each field with its name
/// above it (Title; Track, Disc and Release date side by side; Genre with ⌄; Artist, Album,
/// Album artist, Composer, Comment) and Cancel and Save at the foot, all inside the phone's
/// width; a tap above the sheet reaches nothing under it; ⌄ lists the library's genres; Save
/// writes the title, the genre and the comment into the file and closes the sheet; Cancel
/// closes it and writes nothing.
#[test]
fn the_tag_sheet_9() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone9-tags-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    let songs = vec![song_tagged(&music, 0, "Alpha", &["genre=Rock"]), song_tagged(&music, 1, "Bravo", &["genre=Jazz"])];
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && p.lib.genres.len() == 2 && !p.library_updating());
    settle(&ctx, &mut p);
    let page = p.page.clone();
    // (the phone's song menus open it with the list they show: Previous and Next go through it)
    p.edit_song_info_in(&songs[0], &songs);
    run_until(&ctx, &mut p, "the tags", |p| p.edit_info.as_ref().is_some_and(|e| e.editing()));
    settle(&ctx, &mut p);
    let t = run_clipped(&ctx, &mut p, vec2(W, H));
    for s in ["Edit Tags", "Alpha", "Title", "Track", "Disc", "Release date", "Genre", "Artist", "Album", "Album artist", "Composer", "Comment", "1 of 2", "Cancel", "Save"] {
        assert!(shows(&t, s), "the tag sheet has no {s:?}: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    }
    assert!(shows(&t, &songs[0]), "the sheet shows the song's file: {t:?}");
    assert!(t.iter().any(|(s, _)| s.starts_with("FLAC, 0:03, 8 kHz, 16-bit, Mono")), "the sheet shows the song's format: {t:?}");
    assert!(too_wide(&t).is_empty() && too_left(&t).is_empty(), "the sheet runs past the phone's edges: {:?} {:?}", too_wide(&t), too_left(&t));
    assert!(!shows(&t, "Tag Tools…"), "the sheet has the desktop's computer tools: {t:?}");
    let sheet = p.edit_info.as_ref().unwrap().sheet.clone();
    let (save, cancel) = (sheet.save.expect("Save"), sheet.cancel.expect("Cancel"));
    assert!(cancel.right() < save.left() && save.right() <= W && save.bottom() <= H && save.bottom() > H - 80.0, "Cancel and Save at the foot: {cancel:?} {save:?}");
    let order = ["title", "track", "genre", "artist", "album", "album_artist", "composer", "comment"];
    let rects: Vec<Rect> = order.iter().map(|k| sheet.field(k).unwrap_or_else(|| panic!("no {k} field: {:?}", sheet.fields))).collect();
    for (k, r) in order.iter().zip(&rects) {
        assert!(r.left() >= 0.0 && r.right() <= W && r.bottom() < save.top(), "the {k} field at {r:?} is not on the sheet above Save");
    }
    assert!(rects.windows(2).all(|w| w[0].bottom() <= w[1].top()), "the fields are not one under the other: {rects:?}");
    let (track, disc, date) = (sheet.field("track").unwrap(), sheet.field("disc").unwrap(), sheet.field("date").unwrap());
    assert!((track.top() - date.top()).abs() < 1.0 && track.right() < disc.left() && disc.right() < date.left(), "Track, Disc and Release date side by side");
    // a tap above the sheet reaches nothing under it
    tap(&ctx, &mut p, pos2(W - 30.0, 10.0));
    assert!(p.edit_info.is_some() && p.page == page, "a tap above the sheet went through it");
    assert!(windows(&ctx).iter().any(|r| (r.bottom() - H).abs() < 1.0 && r.width() >= W - 1.0), "the sheet is not across the foot: {:?}", windows(&ctx));
    // ⌄: the library's genres
    tap(&ctx, &mut p, sheet.genre_list.expect("⌄").center());
    settle(&ctx, &mut p);
    let genres = p.edit_info.as_ref().unwrap().sheet.genres.clone();
    let names: Vec<&str> = genres.iter().map(|(g, _)| g.as_str()).collect();
    assert!(names.contains(&"Jazz") && names.contains(&"Rock"), "⌄ lists the library's genres: {names:?}");
    let jazz = genres.iter().find(|(g, _)| g == "Jazz").unwrap().1;
    tap(&ctx, &mut p, jazz.center());
    let genre = realhires::tagedit::FIELDS.iter().position(|f| *f == "genre").unwrap();
    assert_eq!(p.edit_info.as_ref().unwrap().text[genre], "Jazz", "the genre picked from ⌄");
    assert!(!egui::Popup::is_any_open(&ctx), "the list stays open after a genre was picked");
    // typing: the title (the finger at its end) and the comment
    let title = sheet.field("title").unwrap();
    tap(&ctx, &mut p, pos2(title.right() - 8.0, title.center().y));
    run(&ctx, &mut p, vec![Event::Text(" (Live)".into())]);
    let comment = sheet.field("comment").unwrap();
    tap(&ctx, &mut p, comment.center());
    run(&ctx, &mut p, vec![Event::Text("Recorded live".into())]);
    settle(&ctx, &mut p);
    let e = p.edit_info.as_ref().unwrap();
    assert_eq!((e.text[0].as_str(), e.comment.as_str()), ("Alpha (Live)", "Recorded live"), "what was typed");
    // Save writes it and closes the sheet
    tap(&ctx, &mut p, save.center());
    run_until(&ctx, &mut p, "the save", |p| p.edit_info.is_none());
    assert_eq!(realhires::tagedit::read_comment(&songs[0]), "Recorded live", "the comment in the file");
    run_until(&ctx, &mut p, "the library", |p| p.lib.track(&songs[0]).is_some_and(|t| t.title == "Alpha (Live)" && t.genre == "Jazz"));
    assert_eq!(realhires::tagedit::read_comment(&songs[1]), "", "the other song was written to");
    // Cancel closes it and writes nothing
    p.edit_song_info_in(&songs[1], &songs);
    run_until(&ctx, &mut p, "the tags", |p| p.edit_info.as_ref().is_some_and(|e| e.editing()));
    settle(&ctx, &mut p);
    p.edit_info.as_mut().unwrap().comment = "Not this".into();
    settle(&ctx, &mut p);
    let cancel = p.edit_info.as_ref().unwrap().sheet.cancel.unwrap();
    tap(&ctx, &mut p, cancel.center());
    assert!(p.edit_info.is_none(), "Cancel closes the sheet");
    assert_eq!(realhires::tagedit::read_comment(&songs[1]), "", "Cancel wrote the comment");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// APK 1.1, the user's ask of 2026-12-13 ("make bottom tab customizable"): on a phone, Settings →
/// Appearance → Layout has "Tabs at the foot": the tabs in their order with ↑, ↓ and ✕, the other
/// pages with +, five at most, Home, Library or More always among them, and Back to the Default;
/// each change is kept at once and the foot follows it.
#[test]
fn the_tab_chooser_9() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone9-tabs-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    song(&music, 0, "Alpha");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 1 && !p.library_updating());
    settle(&ctx, &mut p);
    // (a screen tall enough for the whole Appearance tab)
    let tall = vec2(W, 5000.0);
    let frames = |ctx: &egui::Context, p: &mut Player| {
        let mut t = vec![];
        for _ in 0..5 {
            t = run_clipped(ctx, p, tall);
        }
        t
    };
    let press = |ctx: &egui::Context, p: &mut Player, key: &str| {
        let at = p.phone.tab_rows.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("{key} is not drawn: {:?}", p.phone.tab_rows)).1.center();
        run_sized(ctx, p, tall, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            run_sized(ctx, p, tall, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        run_sized(ctx, p, tall, vec![Event::PointerGone]);
        for _ in 0..3 {
            run_sized(ctx, p, tall, vec![]);
        }
    };
    let tabs = |p: &Player| p.state.layout.phone_tabs.clone();
    p.go(Page::Settings);
    p.settings_group = crate::pages::settings_tab_of("Appearance");
    p.phone.settings_tab = true;
    let t = frames(&ctx, &mut p);
    for s in ["Tabs at the foot", "Other pages", "Home", "Song Map", "EQ", "Search", "Library", "Albums", "Back to the Default"] {
        if s == "Back to the Default" {
            assert!(!shows(&t, s), "Back to the Default with the default tabs: {t:?}");
        } else {
            assert!(shows(&t, s), "the chooser has no {s:?}: {t:?}");
        }
    }
    assert!(too_wide(&t).is_empty() && too_left(&t).is_empty(), "the chooser runs past the phone's edges: {:?} {:?}", too_wide(&t), too_left(&t));
    // Home is the only tab that leads everywhere: it stays
    press(&ctx, &mut p, "tabs_remove:home");
    assert_eq!(tabs(&p), ["home", "songmap", "eq", "search"], "Home went off the foot");
    press(&ctx, &mut p, "tabs_remove:search");
    assert_eq!(tabs(&p), ["home", "songmap", "eq"]);
    assert_eq!(playerstate::load(None).layout.phone_tabs, ["home", "songmap", "eq"], "the choice is kept");
    press(&ctx, &mut p, "tabs_add:library");
    press(&ctx, &mut p, "tabs_remove:home");
    assert_eq!(tabs(&p), ["songmap", "eq", "library"], "with Library on the foot Home may go");
    press(&ctx, &mut p, "tabs_up:library");
    assert_eq!(tabs(&p), ["songmap", "library", "eq"], "↑ moves a tab left");
    press(&ctx, &mut p, "tabs_down:songmap");
    assert_eq!(tabs(&p), ["library", "songmap", "eq"], "↓ moves a tab right");
    press(&ctx, &mut p, "tabs_add:albums");
    press(&ctx, &mut p, "tabs_add:artists");
    assert_eq!(tabs(&p), ["library", "songmap", "eq", "albums", "artists"]);
    let t = frames(&ctx, &mut p);
    assert!(shows(&t, "Five tabs at most: take one off the foot to add another."), "{t:?}");
    press(&ctx, &mut p, "tabs_add:playlists");
    assert_eq!(tabs(&p).len(), 5, "a sixth tab");
    // the foot follows
    frames(&ctx, &mut p);
    assert!(p.phone.hit("albums").is_some() && p.phone.hit("artists").is_some() && p.phone.hit("home").is_none(), "the foot: {:?}", p.phone.hits);
    press(&ctx, &mut p, "tabs_default");
    assert_eq!(tabs(&p), realhires::layout::PHONE_TABS_DEFAULT);
    assert!(playerstate::load(None).layout.to_json().get("phone_tabs").is_none(), "the default is not written");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// APK 1.1, the Mainstream layout's own phone layout (the user's design of 2026-12-14): the tabs
/// Home, Search, My Library, EQ and Create; Home's chips and lists; Search's buttons; My Library's
/// lists, chips and search box; Create's card; the profile picture at the left opening the
/// drawer; and the full-screen player with its picture behind the controls, the line being sung,
/// the picture alone on a tap, the Lyrics card and page, swipes.
#[test]
fn the_mainstream_layout_9() {
    use crate::phonemain::{HomeChip, LibChip};
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone9-main-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    let a = song(&music.join("a"), 0, "Alpha");
    let b = song(&music.join("a"), 1, "Bravo");
    let c = song_tagged(&music.join("b"), 0, "Charlie", &["artist=Other", "album=Night"]);
    let book = song_tagged(&music.join("c"), 0, "Chapter One", &["artist=Reader", "album=Story"]);
    std::fs::write(a.replace(".flac", ".lrc"), "[00:00.00]We start here\n[00:30.00]Much later\n").unwrap();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 4 && !p.library_updating());
    p.state.layout.style = "mainstream".into();
    p.set_audiobooks(std::slice::from_ref(&book), true);
    let road = p.new_playlist("Road Trip", &[c.clone(), a.clone()]);
    let quiet = p.new_playlist("Quiet", std::slice::from_ref(&b));
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    p.flush_listening();
    p.history.as_ref().unwrap().clear_history();
    for (i, path) in [&a, &c, &c, &book].into_iter().enumerate() {
        let track = p.lib.track(path).unwrap().clone();
        assert!(p.history.as_ref().unwrap().add_play(&track, clock - 1000.0 + i as f64 * 10.0, 30.0));
    }
    p.history_gen += 1;
    p.go(Page::Home);
    let t = settle(&ctx, &mut p);
    let main = |p: &Player, key: &str| p.phone.main.hit(key).unwrap_or_else(|| panic!("{key} was not drawn: {:?}", p.phone.main.hits));
    let album = |p: &Player, path: &str| format!("album:{}", p.lib.album_of(path).unwrap().key);

    // ---- the tabs, left to right
    let xs: Vec<f32> = ["home", "search", "library", "eq", "create"].iter().map(|k| hit(&p, k).x).collect();
    assert!(xs.windows(2).all(|w| w[0] < w[1]), "the tabs in the user's order: {xs:?}");
    for name in ["Home", "Search", "My Library", "EQ", "Create"] {
        assert!(shows(&t, name), "{name}: {t:?}");
    }
    // ---- Home: All, Music and Audiobooks; the playlists played most, the songs played last and their artists
    for name in ["All", "Music", "Audiobooks", "Top Playlists", "Recent Songs", "Recent Artists"] {
        assert!(shows(&t, name), "{name}: {t:?}");
    }
    assert!(main(&p, &format!("playlist:{road}")).left() < main(&p, &format!("playlist:{quiet}")).left(), "the playlist played most first");
    let row = |p: &Player, path: &str| p.phone.main.hit(&format!("song:{path}")).map(|r| r.top());
    assert!(row(&p, &book) < row(&p, &c) && row(&p, &c) < row(&p, &a), "the songs played last, newest first");
    assert!(main(&p, "artist:Other").left() < main(&p, "artist:Band").left(), "their artists, newest first");
    let at = main(&p, "chip:music").center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.phone.main.home_chip, HomeChip::Music);
    assert!(row(&p, &book).is_none() && row(&p, &c).is_some(), "Music leaves the audiobooks out");
    let at = main(&p, "chip:audiobooks").center();
    tap(&ctx, &mut p, at);
    main(&p, &album(&p, &book));
    assert!(row(&p, &c).is_none(), "Audiobooks shows only them");
    let at = main(&p, "chip:all").center();
    tap(&ctx, &mut p, at);
    // a tap on a song plays it (and songs like it)
    let at = main(&p, &format!("song:{c}")).center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(c.clone()));
    if p.is_playing() {
        p.toggle_play();
    }
    // the profile picture at the left opens the drawer, with every page and Settings
    let av = hit(&p, "profile");
    assert!(av.x < 60.0 && av.y < 80.0, "the profile picture at the top left: {av:?}");
    tap(&ctx, &mut p, av);
    let t = settle(&ctx, &mut p);
    assert!(p.phone.drawer && shows(&t, "Settings") && shows(&t, "Albums"), "{t:?}");
    tap(&ctx, &mut p, pos2(W - 20.0, H / 2.0));
    assert!(!p.phone.drawer);

    // ---- Search: its box, then Songs (without the audiobooks) and Audiobooks
    let at = hit(&p, "search");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Search);
    assert!(shows(&t, "Songs") && shows(&t, "Audiobooks"), "{t:?}");
    assert!(main(&p, "tile:songs").top() > 100.0);
    let at = main(&p, "tile:audiobooks").center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Audiobooks);
    let at = hit(&p, "search");
    tap(&ctx, &mut p, at);
    let at = main(&p, "tile:songs").center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::AllSongs);
    let at = hit(&p, "search");
    tap(&ctx, &mut p, at);
    p.search = "Charlie".into();
    p.search_due = Some(Instant::now());
    let mut t = settle(&ctx, &mut p);
    for _ in 0..20 {
        if shows(&t, "Charlie") {
            break;
        }
        t = settle(&ctx, &mut p);
    }
    assert!(shows(&t, "Charlie") && p.phone.main.hit("tile:songs").is_none(), "typed words search: {t:?}");
    p.search.clear();
    p.search_due = Some(Instant::now());

    // ---- My Library: Favourite Songs, Recently Added, the artists and songs played last
    p.toggle_like(&b);
    let at = hit(&p, "library");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Library);
    for name in ["My Library", "Liked Songs", "Recently Added", "Recently Played Artists", "Recently Played Songs", "Playlists", "Albums", "Artists"] {
        assert!(shows(&t, name), "{name}: {t:?}");
    }
    let at = main(&p, "chip:playlists").center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.phone.main.lib_chip, Some(LibChip::Playlists));
    main(&p, "liked");
    main(&p, &format!("playlist:{road}"));
    assert!(p.phone.main.hit("artist:Band").is_none());
    let at = main(&p, "chip:artists").center();
    tap(&ctx, &mut p, at);
    main(&p, "artist:Other");
    assert!(p.phone.main.hit("liked").is_none());
    // a tap on the chosen chip goes back to the overview
    let at = main(&p, "chip:artists").center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.phone.main.lib_chip, None);
    p.phone.main.lib_query = "night".into();
    settle(&ctx, &mut p);
    let night = album(&p, &c);
    assert!(p.phone.main.hit(&night).is_some() && p.phone.main.hit("artist:Band").is_none(), "{:?}", p.phone.main.hits);
    let at = main(&p, &night).center();
    tap(&ctx, &mut p, at);
    assert!(matches!(p.page, Page::Album(_)), "a row opens its page: {:?}", p.page);
    p.phone.main.lib_query.clear();
    let at = hit(&p, "back");
    tap(&ctx, &mut p, at);

    // ---- Create: Playlist and Mood
    let at = hit(&p, "create");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert!(p.phone.main.create && shows(&t, "Playlist") && shows(&t, "Mood"), "{t:?}");
    let at = main(&p, "create:mood").center();
    tap(&ctx, &mut p, at);
    assert!(!p.phone.main.create && p.page == Page::Moods);
    let at = hit(&p, "create");
    tap(&ctx, &mut p, at);
    run(&ctx, &mut p, vec![Event::Key { key: Key::BrowserBack, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    settle(&ctx, &mut p);
    assert!(!p.phone.main.create, "the back gesture closes the card");
    let at = hit(&p, "create");
    tap(&ctx, &mut p, at);
    let at = main(&p, "create:playlist").center();
    tap(&ctx, &mut p, at);
    assert!(p.name_dialog.as_ref().is_some_and(|d| matches!(d.action, crate::player::NameAction::NewPlaylist(_))), "New Playlist asks for a name");
    p.name_dialog = None;
    // EQ: the phone's EQ tab
    let at = hit(&p, "eq");
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Equalizer);

    // ---- the full-screen player: the picture behind everything
    p.play_list(vec![a.clone(), b.clone()], None, "Album");
    run_until(&ctx, &mut p, "Alpha playing", |p| p.now.as_ref().is_some_and(|n| n.path == a));
    p.toggle_full_screen();
    let t = settle(&ctx, &mut p);
    let fs = |p: &Player| p.full_screen.as_ref().expect("the full-screen player").hits.clone();
    let h = fs(&p);
    let b_ = |name: &str| h.button(name).unwrap_or_else(|| panic!("{name} was not drawn: {:?}", h.buttons));
    let pic = h.cover.expect("the picture");
    assert!(pic.top() <= 60.0 && pic.height() > H - 200.0, "the picture fills the screen: {pic:?}");
    for name in ["exit", "more", "thumb", "dislike", "like", "add", "shuffle", "play", "repeat", "play_on", "sleep", "quality", "up_next", "lyrics_card"] {
        b_(name);
    }
    let (like, dislike, add) = (b_("like"), b_("dislike"), b_("add"));
    assert!(dislike.right() <= like.left() + 1.0 && like.right() <= add.left() + 1.0 && (like.center().y - add.center().y).abs() < 1.0, "Dislike, Like and + in the song's row");
    let (shuffle, play, repeat) = (b_("shuffle"), b_("play"), b_("repeat"));
    assert!(shuffle.right() < play.left() && play.right() < repeat.left() && (shuffle.center().y - repeat.center().y).abs() < 1.0, "Shuffle … Play … Repeat");
    let (play_on, sleep, quality, up_next) = (b_("play_on"), b_("sleep"), b_("quality"), b_("up_next"));
    assert!(play_on.right() <= sleep.left() && sleep.right() <= quality.left() && quality.right() <= up_next.left(), "Play On, the sleep timer, the quality, Up Next");
    assert!(play_on.top() > play.bottom() && play.top() > add.bottom(), "the rows from the song down");
    let line = b_("line");
    assert!(shows(&t, "We start here") && line.bottom() < add.top() && line.left() < 40.0, "the line being sung at the bottom left: {line:?}");
    let card = b_("lyrics_card");
    assert!(card.top() < H && card.top() > up_next.bottom(), "the Lyrics card peeks under the player: {card:?}");
    let too = too_wide(&t);
    assert!(too.is_empty(), "inside the screen: {too:?}");
    // a tap on the picture: only the song, the position and the line stay over it
    tap(&ctx, &mut p, pos2(W / 2.0, 300.0));
    let h = fs(&p);
    assert!(p.phone.main.clean && h.button("play").is_none() && h.button("up_next").is_none());
    assert!(h.button("line").is_some() && h.button("add").is_some() && h.seek.is_some(), "{:?}", h.buttons);
    tap(&ctx, &mut p, pos2(W / 2.0, 300.0));
    assert!(!p.phone.main.clean && fs(&p).button("play").is_some());
    // Up Next as a page over the player (APK 1.2, `phonequeue.rs`), and ⌄ takes it down
    let at = fs(&p).button("up_next").unwrap().center();
    tap(&ctx, &mut p, at);
    assert_eq!(fs(&p).up_next_panel, Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))));
    let close = p.phone.queue.hit("close").unwrap().center();
    tap(&ctx, &mut p, close);
    assert!(fs(&p).up_next_panel.is_none());
    // the Lyrics card's button opens the lyrics page: ⌄, the song, the lyrics, the position and Play
    let at = fs(&p).button("lyrics_open").unwrap().center();
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    let h = fs(&p);
    assert!(p.full_screen.as_ref().unwrap().lyrics && h.lyrics.is_some() && h.button("lyrics_close").is_some() && h.seek.is_some() && h.button("play").is_some());
    assert!(shows(&t, "We start here") && shows(&t, "Alpha"), "{t:?}");
    run(&ctx, &mut p, vec![Event::Key { key: Key::BrowserBack, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    settle(&ctx, &mut p);
    assert!(p.full_screen.as_ref().is_some_and(|f| !f.lyrics), "back to the player");
    // a swipe sideways skips, a swipe down leaves
    drag(&ctx, &mut p, pos2(W - 40.0, 300.0), pos2(40.0, 300.0));
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(b.clone()), "a swipe left plays the next song");
    drag(&ctx, &mut p, pos2(W / 2.0, 250.0), pos2(W / 2.0, 650.0));
    assert!(p.full_screen.is_none(), "a swipe down leaves the player");
    // held sideways: the phone's usual player
    p.toggle_full_screen();
    for _ in 0..4 {
        run_sized(&ctx, &mut p, vec2(H, W), vec![]);
    }
    assert!(fs(&p).button("lyrics_card").is_none() && fs(&p).cover.is_some(), "sideways, the usual player");
    p.leave_full_screen();
    if p.is_playing() {
        p.toggle_play();
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The phone's frame with Android's status bar `top` points tall over its top (egui's safe area,
/// as `GuiApp::raw_input_hook()` makes it from Android's content rect).
fn run_safe(ctx: &egui::Context, p: &mut Player, top: f32) -> Texts {
    let m = egui::epaint::MarginF32 { top, bottom: 0.0, left: 0.0, right: 0.0 };
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), safe_area_insets: Some(egui::SafeAreaInsets(m)), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect().intersect(clip))),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    out.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut v));
    out.drop_without_applying_deltas();
    v
}

/// APK 1.1, the user's report on 1.0 of 2026-12-14 ("Weird cut off fixed?", "Why is log this
/// ugly thing"): an album's page reaches up under the status bar, so its cover starts at the
/// screen's top edge (the page's Play is where it is without a status bar) while Back stays below
/// the status bar; and the Log is a page over the whole screen ("Make it like full screen not pop
/// up please") whose entries wrap to the phone's width, with the filter, Copy (which says
/// "Copied") and Open Log Folder (Share Log… on Android) in view under its title, the note
/// without the folder, and Back and the back gesture closing it.
#[test]
fn the_album_page_and_the_log_11() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone11-fixes-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    song(&music, 0, "Alpha");
    song(&music, 1, "Bravo");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && !p.library_updating());
    settle(&ctx, &mut p);
    let key = p.lib.albums[0].key.clone();
    p.go(Page::Album(key));

    // ---- the album page: without a status bar, then under one 48 points tall
    settle(&ctx, &mut p);
    let play = p.phone.hit("hero_play").expect("Play");
    let back = p.phone.hit("back").expect("Back");
    for _ in 0..4 {
        run_safe(&ctx, &mut p, 48.0);
    }
    let t = run_safe(&ctx, &mut p, 48.0);
    assert!(shows(&t, "Album"), "{t:?}");
    let play_under = p.phone.hit("hero_play").expect("Play");
    assert!((play_under.top() - play.top()).abs() < 0.5, "the cover does not start at the screen's top under the status bar: Play at {play_under:?}, without the status bar at {play:?}");
    let back_under = p.phone.hit("back").expect("Back");
    assert!(back_under.top() >= 48.0 && (back_under.top() - back.top() - 48.0).abs() < 0.5, "Back is not below the status bar: {back_under:?}");
    // (the other pages stay below it)
    p.go(Page::Settings);
    for _ in 0..4 {
        run_safe(&ctx, &mut p, 48.0);
    }
    let t = run_safe(&ctx, &mut p, 48.0);
    let under: Vec<&(String, Rect)> = t.iter().filter(|(s, r)| !s.trim().is_empty() && r.is_positive() && r.top() < 47.5).collect();
    assert!(under.is_empty(), "Settings drawn under the status bar: {under:?}");
    settle(&ctx, &mut p);

    // ---- the Log: entries wrapped to the sheet, its buttons in view
    realhires::applog::use_folder(None);
    let long = "Could not reach musicbrainz.org: resolve dns name 'musicbrainz.org:443'; trying again in 4.0 s, and this sentence goes on well past the width of a phone's screen.";
    realhires::applog::warning("webinfo", long);
    realhires::applog::error("playback", "The audio output reported a hiccup (A buffer underrun or overrun occurred); the song played on.");
    p.show_log();
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Log"), "the page's title: {t:?}");
    for at in [pos2(W / 2.0, H / 2.0), pos2(40.0, H - 20.0), pos2(W - 20.0, 10.0)] {
        assert!(ctx.layer_id_at(at).is_some_and(|l| l.order == egui::Order::Middle), "the Log does not cover the screen at {at:?} (the page or the tabs are under the finger)");
    }
    assert!(too_wide(&t).is_empty() && too_left(&t).is_empty(), "the log runs past the phone's edges: {:?} {:?}", too_wide(&t), too_left(&t));
    let entries = t.iter().find(|(s, _)| s.contains("musicbrainz.org:443")).expect("the entries");
    assert!(entries.0.contains("  webinfo\nCould not reach musicbrainz.org") && entries.0.contains("  playback\nThe audio output"), "each entry a line of its time and source over its message: {:?}", entries.0);
    assert!(entries.1.right() <= W, "{entries:?}");
    let w = p.log_win.as_ref().unwrap();
    let title = w.buttons.iter().find(|(n, _)| *n == "title").map(|(_, r)| *r).expect("the title");
    let place = |k: &str| w.buttons.iter().find(|(n, _)| *n == k).map(|(_, r)| *r).unwrap_or_else(|| panic!("{k} not drawn"));
    let (filter, copy, open) = (place("filter"), place("Copy"), place("Open Log Folder"));
    for r in [filter, copy, open] {
        assert!(r.top() > title.bottom() && r.right() <= W && r.bottom() < entries.1.top(), "a button of the log is not in view under its title: {r:?} (title {title:?})");
    }
    assert!(shows(&t, "Errors") && shows(&t, "Warnings") && shows(&t, "Everything") && shows(&t, "Copy") && shows(&t, "Open Log Folder"), "{t:?}");
    assert!(t.iter().any(|(s, _)| s.ends_with("The log is kept for 14 days.")), "the note without the folder: {t:?}");
    tap(&ctx, &mut p, copy.center());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Copied"), "{t:?}");
    // Back closes it, and so does Android's back gesture, which leaves the page under it as it was
    let back = p.log_win.as_ref().unwrap().buttons.iter().find(|(n, _)| *n == "back").map(|(_, r)| *r).expect("Back");
    assert!(back.right() < W / 3.0 && back.bottom() < title.top() + 1.0, "Back above the title at the left: {back:?}");
    tap(&ctx, &mut p, back.center());
    assert!(p.log_win.is_none() && p.page == Page::Settings, "Back did not close the Log");
    p.show_log();
    settle(&ctx, &mut p);
    for pressed in [true, false] {
        run(&ctx, &mut p, vec![Event::Key { key: Key::BrowserBack, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    }
    settle(&ctx, &mut p);
    assert!(p.log_win.is_none() && p.page == Page::Settings, "the back gesture did not close the Log alone");
    realhires::applog::stop();
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Android 1.3.0 (the user's ask of 2026-12-15, "Implement this to default", a picture of a
/// waveform seek bar, and their choice "At the waveform's two ends"): the phone's full-screen
/// player has one row of Previous at its left end, Next at its right end and between them the
/// song's waveform with Play in its middle and the time played and the time left beside it. The
/// waveform moves under Play: what has played is dim on the left, what is to come bright on the
/// right, the bars as tall as the song is loud there. A finger dragging it moves in the song, a
/// tap goes to the time under the finger; the shape is kept in library.sqlite; Layout's Thin bar
/// brings back the row of before.
#[test]
fn the_waveform_seek_bar_13() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone13-wave-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    std::fs::create_dir_all(&music).unwrap();
    // six seconds: loud for three, then 24 dB quieter
    let loud = music.join("00.flac");
    let made = Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=8000:duration=6", "-af", "volume='if(lt(t,3),0.9,0.057)':eval=frame"])
        .args(["-metadata", "title=Loud Then Quiet", "-metadata", "artist=Band", "-metadata", "album=Album", "-metadata", "track=1"])
        .arg(&loud)
        .status()
        .unwrap();
    assert!(made.success());
    let first = realhires::paths::abspath(&loud.to_string_lossy());
    let second = song(&music, 1, "Second");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && !p.library_updating());
    assert_eq!(p.state.layout.phone_seek, "waveform", "the waveform is the default");
    p.play_list(vec![first.clone(), second.clone()], None, "Songs");
    p.toggle_full_screen();
    run_until(&ctx, &mut p, "the song's shape", |p| p.phone.wave.known(&first).is_some_and(|s| s.is_some()));
    p.toggle_play(); // (paused, so the song stays where the test puts it)
    p.seek(3.0);
    let t = settle(&ctx, &mut p);
    // ---- one row: Previous at its left end, Next at its right end, the waveform between them with
    // Play in its middle and the two times beside Play
    let fs = p.full_screen.as_ref().unwrap().hits.clone();
    let b = |k: &str| fs.button(k).unwrap_or_else(|| panic!("no {k}: {:?}", fs.buttons));
    let (prev, next, play, wave, row) = (b("previous"), b("next"), b("play"), fs.seek.unwrap(), fs.transport.unwrap());
    assert!(prev.left() >= 0.0 && prev.center().x < W * 0.15 && next.right() <= W && next.center().x > W * 0.85, "{prev:?} {next:?}");
    assert!(prev.right() <= wave.left() && wave.right() <= next.left() && row.contains_rect(wave), "{prev:?} {wave:?} {next:?}");
    for r in [prev, next, wave] {
        assert!((r.center().y - play.center().y).abs() < 1.0, "one row: {r:?} {play:?}");
    }
    assert!((play.center().x - W / 2.0).abs() < 1.0 && (play.center().x - wave.center().x).abs() < 1.0, "Play in the middle: {play:?}");
    assert!(b("add").bottom() < row.top() && row.bottom() < b("play_on").top(), "between the row of + and the foot: {fs:?}");
    let h = p.phone.wave.hits.clone();
    const PLAY_W: f32 = crate::phonewave::PLAY;
    let (played_pill, left_pill) = (h.played.unwrap(), h.left.unwrap());
    assert!(played_pill.right() <= play.left() && left_pill.left() >= play.right(), "the times beside Play: {played_pill:?} {left_pill:?}");
    assert!(text_at(&t, "0:03").x < play.center().x && text_at(&t, "-0:03").x > play.center().x, "the time played and the time left: {t:?}");
    // the bars: played on the left of Play and dim, to come on its right; the first half loud, the
    // second quiet
    assert!(h.bars.len() > 30, "{:?}", h.bars);
    assert!(h.bars.iter().all(|(r, played)| *played == (r.center().x < play.center().x)), "played on the left only: {:?}", h.bars);
    // (away from the bar under Play, which holds a little of both halves)
    let tallest = |played: bool| h.bars.iter().filter(|(r, p)| *p == played && (r.center().x - play.center().x).abs() > PLAY_W).map(|(r, _)| r.height()).fold(0.0, f32::max);
    assert!(tallest(true) > 2.0 * tallest(false) && tallest(true) > 40.0, "loud, then 24 dB quieter: {} {}", tallest(true), tallest(false));
    let colours: Vec<egui::Color32> = shapes(&ctx, &mut p)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Rect(r) if (r.rect.width() - crate::phonewave::BAR_W).abs() < 0.01 && wave.contains_rect(r.rect) => Some((r.rect.center().x < play.center().x, r.fill)),
            _ => None,
        })
        .fold(vec![egui::Color32::TRANSPARENT; 2], |mut v, (left, c)| {
            if c.a() > v[left as usize].a() {
                v[left as usize] = c;
            }
            v
        });
    assert!(colours[1].a() > 0 && colours[1].a() * 2 < colours[0].a(), "dim on the left, bright on the right: {colours:?}");
    // ---- a finger drags the waveform to the right by a quarter of it: a quarter of the song back
    // (the finger lifted and gone in one frame, as on Android)
    let at = |p: &Player| p.engine.position().unwrap_or(0.0);
    let (from, to) = (pos2(wave.left() + 30.0, wave.center().y), pos2(wave.left() + 30.0 + wave.width() / 4.0, wave.center().y));
    run(&ctx, &mut p, vec![Event::PointerMoved(from)]);
    run(&ctx, &mut p, vec![Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
    for i in 1..=8 {
        run(&ctx, &mut p, vec![Event::PointerMoved(from + (to - from) * (i as f32 / 8.0))]);
    }
    assert!((p.phone.wave.hits.shown - 1.5).abs() < 0.2, "the times follow the finger: {}", p.phone.wave.hits.shown);
    assert!((at(&p) - 3.0).abs() < 0.2, "the song moves only when the finger lets go: {}", at(&p));
    run(&ctx, &mut p, vec![Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }, Event::PointerGone]);
    settle(&ctx, &mut p);
    assert!((at(&p) - 1.5).abs() < 0.2, "let go, the song is a quarter back: {}", at(&p));
    assert!(p.full_screen.is_some() && p.now.as_ref().is_some_and(|n| n.path == first), "still the same song, in full screen");
    // ---- a tap on the waveform's right end: the time under the finger
    let x = wave.right() - 12.0;
    tap(&ctx, &mut p, pos2(x, wave.center().y));
    let want = 1.5 + ((x - wave.center().x) / wave.width()) as f64 * 6.0;
    assert!((at(&p) - want).abs() < 0.2, "a tap goes to {want}: {}", at(&p));
    // ---- Play, Next and Previous
    tap(&ctx, &mut p, play.center());
    assert!(p.is_playing(), "Play plays");
    tap(&ctx, &mut p, play.center());
    assert!(!p.is_playing(), "and pauses");
    tap(&ctx, &mut p, next.center());
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(second.clone()), "Next");
    p.seek(0.0);
    tap(&ctx, &mut p, prev.center());
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(first.clone()), "Previous");
    // the shape is kept with the library, for the next time the song plays
    let kept = realhires::waveform::WaveStore::open(None).unwrap().get(&first).expect("the shape is kept");
    assert_eq!(kept.len(), realhires::waveform::POINTS);
    // ---- Layout's Thin bar: the row of before
    p.change_layout("phone_seek", realhires::json::Value::Str("bar".into()));
    settle(&ctx, &mut p);
    let fs = p.full_screen.as_ref().unwrap().hits.clone();
    let (seek, transport) = (fs.seek.unwrap(), fs.transport.unwrap());
    assert!(seek.height() < 10.0 && seek.bottom() < transport.top() && fs.button("previous").is_none(), "the thin bar above Previous, Play and Next: {fs:?}");
    assert!(playerstate::load(None).layout.thin_seek_bar(), "the choice is kept");
    p.on_exit();
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Every text of a frame with its colour.
fn coloured(ctx: &egui::Context, p: &mut Player) -> Vec<(String, egui::Color32)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, egui::Color32)>) {
        match shape {
            egui::Shape::Text(t) => {
                let c = t.galley.job.sections.first().map(|s| s.format.color).filter(|c| *c != egui::Color32::PLACEHOLDER).unwrap_or(t.fallback_color);
                out.push((t.galley.text().to_string(), c));
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut v = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut v));
    out.drop_without_applying_deltas();
    v
}

/// Android 1.3.0, the user's asks of 2026-12-15 on the full-screen player:
///
/// * "move playing from to the bottom dead space and then make the letters move like name of
///   artist track name": "Playing from" and its name sit between Play On and Up Next at the foot
///   (moving when too long; cut with "…" with the animations off), and a tap opens its page;
/// * "Make these clickable and redirect to respectable pages" (Playback info's stages): Track
///   opens the song's Properties, ReplayGain Settings → Playback at the ReplayGain setting (lit up
///   for a moment), DSP the Equalizer, Volume the phone's volume panel;
/// * "it's difficult to tell what's added at a glance, colour the ones that are added": the +
///   menu's playlists and moods that have the song already are in the accent colour.
#[test]
fn the_player_links_13() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone13-links-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    let songs = vec![song(&music, 0, "First"), song(&music, 1, "Second")];
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && !p.library_updating());
    settle(&ctx, &mut p);
    let long = "A Playlist With A Name Far Too Long For The Foot Of The Player, Which Goes On And On And Still Has More Words To Show";
    let id = p.new_playlist(long, &songs);
    // (as its page plays it: by the playlist's name as kept)
    let name = p.state.playlists.iter().find(|x| x.id == id).unwrap().name.clone();
    assert!(name.starts_with("A Playlist With"), "{name}");
    p.play_list(songs.clone(), None, &name);
    p.toggle_play(); // (paused: nothing moves under the test)
    p.toggle_full_screen();
    let t = settle(&ctx, &mut p);
    // ---- "Playing from" between Play On and Up Next, at the foot
    let fs = p.full_screen.as_ref().unwrap().hits.clone();
    let (play_on, up_next) = (fs.button("play_on").unwrap(), fs.button("up_next").unwrap());
    let source = fs.source.expect("Playing from");
    assert!(source.left() >= play_on.right() && source.right() <= up_next.left(), "between Play On and Up Next: {source:?} {play_on:?} {up_next:?}");
    assert!((source.center().y - play_on.center().y).abs() < 12.0, "at the foot: {source:?} {play_on:?}");
    assert!(text_at(&t, "Playing from").y > H * 0.85, "no longer at the top: {t:?}");
    // (a galley cut with "…" keeps its whole text)
    assert!(t.iter().any(|(s, r)| s.starts_with("A Playlist With") && source.contains_rect(r.shrink(1.0)) && r.width() < W - 120.0), "the long name cut to its room (it moves on a phone that animates): {t:?}");
    tap(&ctx, &mut p, source.center());
    assert!(p.full_screen.is_none() && p.page == Page::Playlist(id.clone()), "a tap opens where the songs play from: {:?}", p.page);
    p.toggle_full_screen();
    settle(&ctx, &mut p);

    // ---- Playback info's stages open their pages
    let open_card = |ctx: &egui::Context, p: &mut Player| {
        if p.full_screen.is_none() {
            p.toggle_full_screen();
        }
        p.open_info();
        settle(ctx, p);
        p.phone_info.rows.clone()
    };
    let rows = open_card(&ctx, &mut p);
    let names: Vec<&str> = rows.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, p.phone_info.steps.iter().map(|(n, _)| *n).collect::<Vec<_>>(), "every stage is a row to tap");
    let t = run(&ctx, &mut p, vec![]);
    assert!(t.iter().filter(|(s, _)| s == "›").count() >= rows.len().min(4), "each row shows it opens a page: {t:?}");
    let row = |rows: &[(&'static str, Rect)], name: &str| rows.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no {name}: {rows:?}")).1;
    // Volume: the phone's volume panel, and the card stays
    tap(&ctx, &mut p, row(&rows, "Volume").center());
    assert!(p.info.is_some() && p.phone_info.volume_panels == 1, "Volume asks for the phone's volume panel: {:?} {} {rows:?} {:?}", p.info.is_some(), p.phone_info.volume_panels, p.phone_info.card);
    // ReplayGain: Settings → Playback, scrolled to ReplayGain, lit up for a moment
    tap(&ctx, &mut p, row(&rows, "ReplayGain").center());
    assert!(p.info.is_none() && p.full_screen.is_none() && p.page == Page::Settings && p.phone.settings_tab, "Settings");
    assert_eq!(p.settings_group, crate::pages::settings_tab_of("Playback"));
    assert!(matches!(p.phone.setting_focus, Some(("replaygain", Some(_)))), "{:?}", p.phone.setting_focus);
    let t = run(&ctx, &mut p, vec![]);
    let at = text_at(&t, "ReplayGain");
    assert!(at.y > 0.0 && at.y < H - 60.0, "scrolled to ReplayGain: {at:?}");
    for _ in 0..(crate::phoneinfo::LIT_S * 70.0) as usize {
        run(&ctx, &mut p, vec![]);
    }
    assert!(p.phone.setting_focus.is_none(), "the light goes out: {:?}", p.phone.setting_focus);
    p.go_back();
    // DSP: the Equalizer
    let rows = open_card(&ctx, &mut p);
    tap(&ctx, &mut p, row(&rows, "DSP").center());
    assert!(p.info.is_none() && p.full_screen.is_none() && p.page == Page::Equalizer, "DSP opens the Equalizer: {:?}", p.page);
    // Track: the song's Properties
    let rows = open_card(&ctx, &mut p);
    tap(&ctx, &mut p, row(&rows, "Track").center());
    assert!(p.info.is_none() && p.edit_info.is_some(), "Track opens the song's Properties");
    p.edit_info = None;
    settle(&ctx, &mut p);

    // ---- the + menu: what has the song already in the accent colour
    if p.full_screen.is_none() {
        p.toggle_full_screen();
    }
    settle(&ctx, &mut p);
    let add = p.full_screen.as_ref().unwrap().hits.button("add").expect("+");
    tap(&ctx, &mut p, add.center());
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, text_at(&t, "Happy"));
    assert!(p.moods.map.get(&songs[0]).is_some_and(|m| m.in_mood("Happy")), "the song went into Happy");
    tap(&ctx, &mut p, add.center());
    settle(&ctx, &mut p);
    let c = coloured(&ctx, &mut p);
    let colour = |s: &str| c.iter().rev().find(|(x, _)| x == s).unwrap_or_else(|| panic!("no {s}: {c:?}")).1;
    let plain = colour("New Playlist…");
    assert_ne!(colour("Happy"), plain, "a mood with the song stands out");
    assert_eq!(colour("Sad"), plain, "the others do not");
    assert!(c.iter().any(|(x, col)| x.starts_with("A Playlist With") && *col == colour("Happy")), "a playlist with the song in the same colour: {c:?}");

    // ---- the home-screen widget's Like and Dislike (Widget.java → androidmedia 8 and 9): the
    // song playing is liked or disliked, and the widget is told which
    use crate::mediacontrols::Asked;
    let now = p.now.as_ref().unwrap().path.clone();
    assert_eq!(crate::androidmedia::asked_of_action(8, 0), Some(Asked::Like));
    p.media.press(Asked::Like);
    run(&ctx, &mut p, vec![]);
    assert!(p.state.is_liked(&now) && p.media_shown().opinion == 1, "Like");
    p.media.press(Asked::Dislike);
    run(&ctx, &mut p, vec![]);
    assert!(p.state.is_disliked(&now) && !p.state.is_liked(&now) && p.media_shown().opinion == -1, "Dislike");
    p.media.press(Asked::Dislike);
    run(&ctx, &mut p, vec![]);
    assert!(!p.state.is_disliked(&now) && p.media_shown().opinion == 0, "Dislike again takes it back");
}

/// Android 1.3.0 (the user's ask of 2026-12-15, "Is it possible for a feature where I tilt my
/// phone, the jacket also looks like moving", then "Yes please" to a tilt with a switch in
/// Settings): the full-screen player's cover follows the phone's tilt (`phonetilt.rs`, here a
/// reading given by the test in place of the sensor), drawn larger so no edge shows and kept to
/// the cover's place; the sensor listens only while the player shows; Settings → Appearance →
/// "Move the cover when the phone tilts" (a phone's setting only) off keeps the cover still.
/// Android 1.4.0: "How strongly the cover moves" (Lively by default) sets how far it moves at
/// most, and the picture is drawn that much larger.
#[test]
fn the_cover_follows_the_tilt_13() {
    use crate::phonetilt::{GENTLE, LIVELY, STRONG};
    const MAX: f32 = LIVELY.max;
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone13-tilt-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("music");
    let songs: Vec<String> = ["Alpha", "Bravo"].iter().enumerate().map(|(i, t)| song(&music, i, t)).collect();
    let made = Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=0x2850c8:s=64x64", "-frames:v", "1"])
        .arg(music.join("cover.png"))
        .status()
        .unwrap();
    assert!(made.success());
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    assert!(cfg.tilt_cover, "on by default");
    let info = Settings::field_info().into_iter().find(|f| f.name == "tilt_cover").expect("the setting");
    assert_eq!(info.group, "Appearance");
    assert!(realhires::settings::PHONE_ONLY.contains(&"tilt_cover"), "a phone's setting only");
    assert_eq!(cfg.tilt_strength, "Lively", "lively by default (Android 1.4.0)");
    let info = Settings::field_info().into_iter().find(|f| f.name == "tilt_strength").expect("the strength");
    assert_eq!(info.group, "Appearance");
    assert!(realhires::settings::PHONE_ONLY.contains(&"tilt_strength"), "a phone's setting only");
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == 2 && !p.library_updating());
    p.phone.tilt.test_reading = Some(vec2(0.0, 1.0)); // (held upright)
    p.play_list(songs.clone(), None, "Songs");
    p.toggle_play(); // (paused: nothing else moves under the test)
    p.toggle_full_screen();
    run_until(&ctx, &mut p, "the cover across the screen", |p| p.full_screen.as_ref().is_some_and(|f| f.hits.seamless.is_some()));
    settle(&ctx, &mut p);
    let across = p.full_screen.as_ref().unwrap().hits.seamless.unwrap();
    assert!(p.phone.tilt.listening, "the sensor listens while the player shows");
    // (the cover's picture: its rectangle and the rectangle it is kept to)
    let drawn = |ctx: &egui::Context, p: &mut Player| -> Vec<(Rect, Rect)> {
        fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<(Rect, Rect)>) {
            match shape {
                egui::Shape::Rect(r) if r.fill_texture_id() != egui::TextureId::default() => out.push((r.rect, clip)),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
                _ => {}
            }
        }
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), ..Default::default() };
        let out = ctx.run_ui(raw, |ui| p.ui(ui));
        let mut v = vec![];
        out.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut v));
        out.drop_without_applying_deltas();
        v
    };
    let big = across.expand(MAX);
    let same_size = |r: &Rect| (r.width() - big.width()).abs() < 0.5 && (r.height() - big.height()).abs() < 0.5;
    let still = drawn(&ctx, &mut p);
    assert!(still.iter().any(|(r, _)| (r.min - big.min).length() < 0.5 && (r.max - big.max).length() < 0.5), "held still: the cover a little larger, in its place: {still:?} {across:?}");
    assert_eq!(p.phone.tilt.shown, egui::Vec2::ZERO);
    // the right side tips down: the cover slides right, at most MAX, and never shows under its fade
    p.phone.tilt.test_reading = Some(vec2(-0.25, 0.97));
    for _ in 0..6 {
        run(&ctx, &mut p, vec![]);
    }
    let s = p.phone.tilt.shown;
    assert!(s.x > 4.0 && s.x <= MAX && s.y.abs() <= MAX, "the cover moves with the turn: {s:?}");
    let moved = drawn(&ctx, &mut p);
    let (r, clip) = moved.iter().find(|(r, _)| same_size(r)).copied().unwrap_or_else(|| panic!("the cover: {moved:?}"));
    assert!(r.center().x > across.center().x + 4.0, "the cover moved right: {r:?} {across:?}");
    assert!(r.left() <= 0.0 && r.right() >= W && r.top() <= 0.0, "no edge shows: {r:?}");
    assert!(clip.bottom() <= across.bottom() + 0.5, "kept to the cover's place: {clip:?} {across:?}");
    // held at the new angle, it goes back to its place
    for _ in 0..800 {
        run(&ctx, &mut p, vec![]);
    }
    assert!(p.phone.tilt.shown.length() < 0.5, "settled back: {:?}", p.phone.tilt.shown);
    // the other strengths: the picture as much larger as each moves it at most
    for k in [GENTLE, STRONG] {
        p.scanner.cfg.tilt_strength = if k == GENTLE { "Gentle" } else { "Strong" }.into();
        let big = across.expand(k.max);
        let now = drawn(&ctx, &mut p);
        assert!(now.iter().any(|(r, _)| (r.min - big.min).length() < 0.5 && (r.max - big.max).length() < 0.5), "{k:?}: {now:?}");
    }
    p.scanner.cfg.tilt_strength = "Lively".into();
    // the player left: the sensor stops
    p.leave_full_screen();
    settle(&ctx, &mut p);
    assert!(!p.phone.tilt.listening, "the sensor stops when the player is left");
    // the setting off: the cover stays still, and the sensor off
    p.scanner.cfg.tilt_cover = false;
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let off = drawn(&ctx, &mut p);
    let across = p.full_screen.as_ref().unwrap().hits.seamless.unwrap();
    assert!(off.iter().any(|(r, _)| *r == across) && !off.iter().any(|(r, _)| same_size(r)), "the cover in its place, not larger: {off:?}");
    assert!(!p.phone.tilt.listening && p.phone.tilt.shown == egui::Vec2::ZERO, "the sensor off");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A library of 14 songs (four albums by three artists) with likes, two playlists and plays, in
/// the layout `style`, on its Home (Android 1.6.0).
fn themed(tmp: &std::path::Path, style: &str) -> (egui::Context, Player, Vec<String>) {
    isolate(tmp);
    let music = tmp.join("music");
    let mut songs = vec![];
    for (d, artist, n) in [("a", "Ada", 4), ("b", "Ada", 4), ("c", "Ben", 3), ("d", "Cy", 3)] {
        for i in 0..n {
            let (artist, album) = (format!("artist={artist}"), format!("album=Album {d}"));
            songs.push(song_tagged(&music.join(d), i, &format!("Song {d}{i}"), &[&artist, &album]));
        }
    }
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    let n = songs.len();
    run_until(&ctx, &mut p, "the library index", |p| p.lib.tracks.len() == n && !p.library_updating());
    p.state.layout.style = style.into();
    for s in &songs[..3] {
        p.state.set_liked(s, true);
    }
    p.new_playlist("Road Trip", &songs[2..6]);
    p.new_playlist("Quiet", &songs[..2]);
    let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    p.flush_listening();
    p.history.as_ref().unwrap().clear_history();
    for (i, path) in songs.iter().take(12).enumerate() {
        let track = p.lib.track(path).unwrap().clone();
        assert!(p.history.as_ref().unwrap().add_play(&track, clock - 5000.0 + i as f64 * 10.0, 30.0));
    }
    p.history_gen += 1;
    p.phone.started = false; // (the first tab is opened again, by the layout's own tabs)
    settle(&ctx, &mut p);
    (ctx, p, songs)
}

/// Where Home, Collection or Recents drew `key`.
fn home_at(p: &Player, key: &str) -> Rect {
    p.phone.home.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("{key} was not drawn: {:?}", p.phone.home)).1
}

/// The texts of the page that run past the phone's edges, cut as they are seen.
fn past_the_edges(ctx: &egui::Context, p: &mut Player) -> Vec<String> {
    let t = run_clipped(ctx, p, vec2(W, H));
    too_wide(&t).into_iter().chain(too_left(&t)).collect()
}

/// Android 1.6.0, the Ethical layout on a phone (the user's ask of 2026-12-22): the tabs Home,
/// Explore, Collection, EQ and Search with the profile picture at their top left; Home's
/// shortcuts and rows with View all; Collection's cards and playlists, which with the tabs reach
/// every page; and its own choice of tabs.
#[test]
fn the_ethical_layout_16() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone16-ethical-{}", std::process::id()));
    let (ctx, mut p, songs) = themed(&tmp, "ethical");
    let t = settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Home);
    let xs: Vec<f32> = ["home", "songmap", "library", "eq", "search"].iter().map(|k| hit(&p, k).x).collect();
    assert!(xs.windows(2).all(|w| w[0] < w[1]), "the tabs' order: {xs:?}");
    for name in ["Home", "Explore", "Collection", "EQ", "Search", "Liked Songs", "Made for You", "Recently Played", "View all"] {
        assert!(shows(&t, name), "{name}: {t:?}");
    }
    assert_eq!(past_the_edges(&ctx, &mut p), Vec::<String>::new());
    assert!(p.phone.hit("menu").is_none(), "Collection leads to every page, so Home has no menu button");
    // the shortcuts stand two across, Liked Songs first
    let shorts: Vec<Rect> = p.phone.home.iter().filter(|(k, _)| k.starts_with("short/")).map(|(_, r)| *r).collect();
    assert!(shorts.len() >= 4 && shorts.len() % 2 == 0, "{:?}", p.phone.home);
    assert!(shorts[0] == home_at(&p, "short/liked") && shorts[1].left() > shorts[0].right() && shorts[1].top() == shorts[0].top());
    // the profile picture at the top left of every tab
    for (key, page) in [("songmap", Page::SongMap), ("library", Page::Library), ("eq", Page::Equalizer), ("search", Page::Search), ("home", Page::Home)] {
        let at = hit(&p, key);
        tap(&ctx, &mut p, at);
        assert_eq!(p.page, page);
        let av = hit(&p, "profile");
        assert!(av.x < 60.0 && av.y < 80.0, "the profile picture on {page:?}: {av:?}");
        assert_eq!(past_the_edges(&ctx, &mut p), Vec::<String>::new(), "{page:?}");
    }
    // a shortcut and a heading open their pages; a song played last plays, with songs like it
    let at = home_at(&p, "short/liked").center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Liked);
    let at = hit(&p, "home");
    tap(&ctx, &mut p, at);
    let at = home_at(&p, "more:mixes").center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::ForYou);
    let at = hit(&p, "home");
    tap(&ctx, &mut p, at);
    let at = home_at(&p, &format!("played/song:{}", songs[11])).center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(songs[11].clone()));
    assert!(p.queue_name.starts_with(crate::songslike::QUEUE), "{}", p.queue_name);
    if p.is_playing() {
        p.toggle_play();
    }
    // Collection: a card opens its page, a playlist shows its count and opens
    let at = hit(&p, "library");
    tap(&ctx, &mut p, at);
    let at = home_at(&p, "collection:albums").center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Albums);
    p.go(Page::Library);
    // (a screen tall enough for all of it)
    let tall = vec2(W, 2600.0);
    let mut t = vec![];
    for _ in 0..4 {
        t = run_clipped(&ctx, &mut p, tall);
    }
    for name in ["Road Trip", "4 songs", "Quiet", "New Playlist…", "Quality Check", "Settings"] {
        assert!(shows(&t, name), "{name}: {t:?}");
    }
    // every page of the sidebar and of the Library page is a tab or here
    let drawn: Vec<String> = t.iter().map(|(s, _)| s.clone()).collect();
    for e in p.library_entries() {
        let name = if e.page == Page::SongMap { "Explore".to_string() } else { e.name };
        let other = if name == "All Songs" { "Songs".to_string() } else { name.clone() };
        assert!(drawn.contains(&name) || drawn.contains(&other), "{name} is out of reach: {drawn:?}");
    }
    for key in realhires::layout::shown_sidebar(&p.state.layout, &p.sidebar_available()) {
        if realhires::layout::is_heading(&key) || matches!(key.as_str(), "library" | "new_playlist") || key.starts_with(realhires::layout::PLAYLIST_PREFIX) {
            continue;
        }
        let tab = matches!(key.as_str(), "home" | "songmap" | "search");
        assert!(tab || p.phone.home.iter().any(|(k, _)| *k == format!("collection:{key}")), "{key} is out of reach: {:?}", p.phone.home);
    }
    // the tabs are the layout's own: another layout keeps the user's
    p.state.layout = realhires::layout::set_phone_tabs(&p.state.layout, &["home", "library", "albums"]);
    settle(&ctx, &mut p);
    assert!(p.phone.hit("albums").is_some() && p.phone.hit("eq").is_none());
    p.state.layout.style = "standard".into();
    settle(&ctx, &mut p);
    assert!(p.phone.hit("eq").is_some() && p.phone.hit("albums").is_none(), "the standard layout's tabs changed: {:?}", p.phone.hits);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Android 1.6.0, the Skin Head layout on a phone: the bar at the top (Home, Library, EQ, search,
/// More, the profile picture) and no tabs at the foot; Home's rows of songs with See more;
/// Library's tabs with Sort; Recents; and More, which reaches every page.
#[test]
fn the_skin_head_layout_16() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-phone16-skinhead-{}", std::process::id()));
    let (ctx, mut p, songs) = themed(&tmp, "skinhead");
    let t = settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Home);
    let bar: Vec<Pos2> = ["home", "library", "eq", "search", "more", "profile"].iter().map(|k| hit(&p, k)).collect();
    assert!(bar.windows(2).all(|w| w[0].x < w[1].x) && bar.iter().all(|b| b.y < 60.0), "the bar at the top: {bar:?}");
    for name in ["Songs for You", "Recently Played", "See more"] {
        assert!(shows(&t, name), "{name}: {t:?}");
    }
    assert_eq!(past_the_edges(&ctx, &mut p), Vec::<String>::new());
    // songs stand three over each other, the next three beside them
    let row: Vec<Rect> = p.phone.home.iter().filter(|(k, _)| k.starts_with("songs/")).map(|(_, r)| *r).collect();
    assert!(row.len() > 3 && row[1].top() > row[0].top() && row[2].left() == row[0].left() && row[3].left() > row[0].right() - 1.0, "{row:?}");
    let first = p.phone.home.iter().find_map(|(k, r)| k.strip_prefix("songs/song:").map(|s| (s.to_string(), r.center()))).unwrap();
    tap(&ctx, &mut p, first.1);
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(first.0), "a tap plays the song");
    if p.is_playing() {
        p.toggle_play();
    }
    let at = home_at(&p, "more:songs").center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Mix("daily".into()));
    // a page opened from another has Back, Home and Library
    let at = hit(&p, "back");
    assert!(at.x < hit(&p, "home").x && p.phone.hit("eq").is_none());
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Home);
    // Library: its five tabs, Recents first
    let at = hit(&p, "library");
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    assert_eq!(p.page, Page::RecentlyPlayed);
    for name in ["Recents", "Albums and Artists", "Song History", "Play", "Clear history…"] {
        assert!(shows(&t, name), "{name}: {t:?}");
    }
    assert!(p.phone.home.iter().any(|(k, _)| k.starts_with("recents/album:")) && p.phone.home.iter().any(|(k, _)| k.starts_with("recents/artist:")), "{:?}", p.phone.home);
    assert_eq!(p.phone.rows.first().map(|r| r.0.clone()), Some(songs[11].clone()), "the songs played last, newest first");
    let at = p.phone.rows[1].1.center();
    tap(&ctx, &mut p, at);
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(songs[10].clone()));
    if p.is_playing() {
        p.toggle_play();
    }
    let chip = |p: &Player, key: &str| p.skinhead.hits.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("{key}: {:?}", p.skinhead.hits)).1;
    for (key, page, sort) in [
        ("playlists", Page::Playlists, false),
        ("artists", Page::Artists, true),
        ("albums", Page::Albums, true),
        ("songs", Page::AllSongs, true),
    ] {
        let at = chip(&p, &format!("tab:{key}")).center();
        tap(&ctx, &mut p, at);
        assert_eq!(p.page, page);
        let t = settle(&ctx, &mut p);
        assert_eq!(t.iter().any(|(s, _)| s.starts_with("Sort:")), sort, "Sort on {page:?}: {t:?}");
        assert_eq!(past_the_edges(&ctx, &mut p), Vec::<String>::new(), "{page:?}");
    }
    // Sort on Songs: by title, then the other way round
    let at = chip(&p, "sort").center();
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    let at = text_at(&t, "Title");
    tap(&ctx, &mut p, at);
    assert_eq!(p.phone.rows.first().map(|r| r.0.clone()), Some(songs[0].clone()));
    let at = chip(&p, "sort").center();
    tap(&ctx, &mut p, at);
    let t = settle(&ctx, &mut p);
    // (the whole menu shows: its last row was cut off, and a tap on it did nothing)
    let last = run_clipped(&ctx, &mut p, vec2(W, H)).into_iter().find(|(s, _)| s == "Descending").expect("Descending").1;
    assert!(last.height() > 8.0, "Descending is cut off: {last:?}");
    let at = text_at(&t, "Descending");
    tap(&ctx, &mut p, at);
    assert_eq!(p.phone.rows.first().map(|r| r.0.clone()), Some(songs[13].clone()), "Descending");
    // Library comes back to its tab shown last, from another page too
    let at = hit(&p, "eq");
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Equalizer);
    let at = hit(&p, "library");
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::AllSongs);
    // More: the drawer from the right, with every page of the Library page, Settings among them
    let at = hit(&p, "more");
    tap(&ctx, &mut p, at);
    assert!(p.phone.drawer);
    let mut t = vec![];
    for _ in 0..4 {
        t = run_clipped(&ctx, &mut p, vec2(W, 2600.0));
    }
    let title = t.iter().find(|(s, _)| s == "More").expect("the drawer's title").1;
    assert!(title.left() > 60.0, "the drawer stands at the right: {title:?}");
    for name in p.library_entries().into_iter().map(|e| e.name).chain(["Settings".into(), "Quality Check".into(), "Your Stats".into()]) {
        assert!(shows(&t, &name), "{name} is out of reach: {t:?}");
    }
    settle(&ctx, &mut p);
    tap(&ctx, &mut p, pos2(20.0, H / 2.0));
    assert!(!p.phone.drawer);
    // the Library page is no page of its own here, and an album still fills the screen
    p.go(Page::Library);
    settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Home);
    let key = p.lib.album_of(&songs[0]).unwrap().key.clone();
    p.go(Page::Album(key));
    settle(&ctx, &mut p);
    assert!(p.phone.hit("library").is_none() && p.phone.hit("back").is_some());
    let _ = std::fs::remove_dir_all(&tmp);
}
