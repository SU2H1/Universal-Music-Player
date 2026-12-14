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
//! * a desktop-sized window keeps the theme's own layout.

use egui::{pos2, vec2, Event, Key, PointerButton, Pos2, Rect};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{Page, Player};

const W: f32 = 412.0;
const H: f32 = 915.0;

fn song(dir: &std::path::Path, n: usize, title: &str) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let out = dir.join(format!("{n:02}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=3", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Band".to_string(), "album=Album".to_string(), format!("track={}", n + 1)];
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
    swipe(&ctx, &mut p, pos2(60.0, 300.0), pos2(W - 60.0, 310.0));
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

    // ---- Search: the page with its box, which takes the keyboard and finds a song
    let at = hit(&p, "search");
    tap(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Search);
    settle(&ctx, &mut p);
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
    assert!(cover.bottom() < title.top() && title.bottom() < seek.top() && seek.bottom() < transport.top(), "{fs:?}");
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
    assert!(p.full_screen.as_ref().unwrap().hits.up_next_panel.is_some(), "Up Next takes the cover's place");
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
    // window (the user's words of 2026-12-14: "make it like a pop up in the picture"); its gear
    // opens all of it as a sheet across the screen, standing on its foot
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
    settle(&ctx, &mut p);
    let gear = p.phone_info.gear.expect("the card's gear");
    tap(&ctx, &mut p, gear.center());
    let t = settle(&ctx, &mut p);
    assert!(p.info.as_ref().is_some_and(|i| i.full) && p.phone_info.card.is_none(), "the gear opens all of Playback info");
    let shown = windows(&ctx);
    assert!(!shown.is_empty(), "all of Playback info is no sheet");
    for r in &shown {
        assert!(r.left() >= -0.5 && r.right() <= W + 0.5 && r.width() >= W - 1.0, "a window at {r:?} is no sheet across the {W} pt screen");
        assert!((r.bottom() - H).abs() <= 1.0 && r.top() >= crate::phone::SHEET_TOP - 1.0, "a window at {r:?} does not stand on the screen's foot");
    }
    assert!(too_left(&t).is_empty() && too_wide(&t).is_empty(), "Playback info runs past the phone's edges: {:?} {:?}", too_left(&t), too_wide(&t));
    p.info = None;
    p.eq_open = false;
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
    assert!(title.bottom() < seek.top() && seek.bottom() < transport.top(), "{side:?}");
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
    let shown = pictures(&ctx, &mut p);
    assert!(shown.iter().any(|r| (r.min - across.min).length() < 0.5 && (r.max - across.max).length() < 0.5), "the cover is not painted across the screen: {shown:?}");
    assert!(!shown.contains(&square), "the square jacket is painted over the cover: {shown:?}");
    assert!(p.covers.colour(&p.lib.tracks[0].song().album_key()).is_some(), "the cover's colour is known");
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
    for s in ["Save as preset…", "Rename…", "Delete…", "Import…", "Export…", "Reset to Flat", "Lock the equalizer"] {
        assert!(shows(&t, s), "⋮ has no {s}: {t:?}");
    }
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
    let _ = std::fs::remove_dir_all(&tmp);
}
