//! 2.28 (the user's asks of 2026-12-10; the tests, Rust app only), headlessly in a
//! 1024 x 768 window like the CI runners' screens:
//!
//! * a picture per profile: Picture… on Settings → Profiles, a premade picture, back to the
//!   first letter, a picture of the user's own (made square beside profiles.json; a file
//!   that is no picture is refused in the window);
//! * each profile's stats: its plays and minutes under its name, Stats… with its plays,
//!   liked songs and playlists, Use This Profile;
//! * the profile button: at the top right in Mainstream (beside Home and the search box in
//!   the middle of the top bar), at the top left of the Ethical sidebar, at the top right
//!   next to the search box in Skin Head, none in the standard layout; its menu opens Your
//!   Stats, Who's Listening?, Profile Picture and Settings → Profiles (Use Profiles… while
//!   they are off);
//! * Mainstream's Now Playing view at the right: the song, Like, the lyrics, the next song,
//!   Open Queue, Full screen, Hide and the playback bar's button;
//! * a theme clicked on Settings → Appearance brings its layout.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Event, Key, PointerButton, Pos2, Rect};
use realhires::profiles::{self, FIRST, OWN_PICTURE};
use realhires::settings::Settings;
use realhires::{i18n, musiclib, playerstate};

use crate::pages::PROFILES_GROUP;
use crate::player::{Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

type Texts = Vec<(String, Rect)>;

fn isolate(tmp: &Path) {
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
    std::env::set_var(realhires::recap::RECAPS_ENV, tmp.join("recaps.json"));
    std::env::set_var(realhires::applog::LOGS_ENV, tmp.join("logs"));
    std::env::remove_var(profiles::ENV);
    std::env::remove_var(realhires::genremap::ENV);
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
    settle(ctx, p);
}

fn key(ctx: &egui::Context, p: &mut Player, k: Key) {
    for pressed in [true, false] {
        run(ctx, p, vec![Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    }
    settle(ctx, p);
}

fn shows(texts: &Texts, text: &str) -> bool {
    texts.iter().any(|(t, _)| t == text)
}

fn names(texts: &Texts) -> Vec<&String> {
    texts.iter().map(|t| &t.0).collect()
}

fn hit(hits: &[(String, Rect)], key: &str) -> Rect {
    hits.iter().find(|(k, _)| k == key).map(|(_, r)| *r).unwrap_or_else(|| panic!("{key} was not drawn: {:?}", hits.iter().map(|h| &h.0).collect::<Vec<_>>()))
}

fn menu_hit(p: &Player, key: &str) -> Rect {
    p.profiles.menu_hits.iter().find(|(k, _)| *k == key).map(|(_, r)| *r).unwrap_or_else(|| panic!("{key} is not in the menu: {:?}", p.profiles.menu_hits))
}

/// Open the profile button's menu and click `entry` in it.
fn from_profile_menu(ctx: &egui::Context, p: &mut Player, entry: &str) {
    let button = p.profiles.button.expect("the profile button is drawn");
    click(ctx, p, button.center());
    let at = menu_hit(p, entry).center();
    click(ctx, p, at);
}

/// The profile in use is process-wide: the first again when a test ends, passed or not.
struct FirstAgain;

impl Drop for FirstAgain {
    fn drop(&mut self) {
        profiles::set_active(FIRST);
        i18n::set_thread_language("English");
    }
}

fn track(path: &str) -> musiclib::Track {
    musiclib::Track { path: path.into(), title: "Song".into(), artist: "Ann".into(), duration: 200.0, ..Default::default() }
}

fn picture(tmp: &Path) -> std::path::PathBuf {
    let out = tmp.join("me.png");
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg"))
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=blue:s=200x120", "-frames:v", "1"])
        .arg(&out)
        .status()
        .unwrap()
        .success());
    out
}

fn new_player(tmp: &Path, cfg: Settings) -> (egui::Context, Player) {
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let p = Player::new(&ctx, cfg, vec![]);
    let _ = tmp;
    (ctx, p)
}

fn plain_settings() -> Settings {
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    cfg.theme = "Light".into();
    cfg
}

#[test]
fn profile_pictures_and_stats_228() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _first = FirstAgain;
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-profiles228-{}", std::process::id()));
    isolate(&tmp);
    let (ctx, mut p) = new_player(&tmp, plain_settings());
    settle(&ctx, &mut p);
    p.set_profiles_on(true);
    let mika = p.add_profile("Mika").unwrap();
    p.settings_group = crate::pages::settings_tab_of(PROFILES_GROUP);
    p.go(Page::Settings);
    let t = settle(&ctx, &mut p);
    assert_eq!(t.iter().filter(|(s, _)| s == "Nothing played yet").count(), 2, "{:?}", names(&t));

    // ---- each profile's plays under its name, worked out again with new plays
    let h = p.history.as_ref().unwrap();
    assert!(h.add_play(&track("/m/a.flac"), 1000.0, 120.0));
    profiles::set_active(&mika);
    assert!(h.add_play(&track("/m/b.flac"), 2000.0, 60.0));
    assert!(h.add_play(&track("/m/c.flac"), 3000.0, 60.0));
    profiles::set_active(FIRST);
    p.history_gen += 1;
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "1 play · 2 minutes") && shows(&t, "2 plays · 2 minutes"), "{:?}", names(&t));

    // ---- Stats…: another profile's numbers, Use This Profile
    let at = hit(&p.profiles.settings_hits, &format!("stats:{mika}")).center();
    click(&ctx, &mut p, at);
    assert_eq!(p.profiles.stats_win.as_deref(), Some(mika.as_str()));
    let t = settle(&ctx, &mut p);
    for s in ["Profile Stats", "Mika", "Plays", "Minutes listened", "Liked Songs", "Playlists", "Use This Profile", "Your top song"] {
        assert!(shows(&t, s), "{s} in the window: {:?}", names(&t));
    }
    let s = p.profile_stats(&mika);
    assert_eq!((s.stats.plays, s.liked, s.playlists), (2, 0, 0));
    key(&ctx, &mut p, Key::Escape);
    assert!(p.profiles.stats_win.is_none(), "Esc closes it");
    // the profile in use: its likes as they are now, Open Your Stats
    p.toggle_like("/m/a.flac");
    let at = hit(&p.profiles.settings_hits, &format!("stats:{FIRST}")).center();
    click(&ctx, &mut p, at);
    assert_eq!(p.profile_stats(FIRST).liked, 1);
    let t = settle(&ctx, &mut p);
    let open = t.iter().find(|(s, _)| s == "Open Your Stats").map(|(_, r)| r.center()).expect("Open Your Stats");
    click(&ctx, &mut p, open);
    assert_eq!(p.page, Page::Stats);
    assert!(p.profiles.stats_win.is_none());

    // ---- Picture…: a premade picture, kept in profiles.json; back to the first letter
    p.settings_group = crate::pages::settings_tab_of(PROFILES_GROUP);
    p.go(Page::Settings);
    settle(&ctx, &mut p);
    let at = hit(&p.profiles.settings_hits, &format!("picture:{FIRST}")).center();
    click(&ctx, &mut p, at);
    assert!(p.profiles.picture_win.as_ref().is_some_and(|w| w.id == FIRST));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Profile Picture") && shows(&t, "Choose a Picture…") && shows(&t, "Use the First Letter"), "{:?}", names(&t));
    let tiles: Vec<String> = p.profiles.picture_win.as_ref().unwrap().hits.keys().filter(|k| k.starts_with("premade:")).cloned().collect();
    assert_eq!(tiles.len(), profiles::PREMADE.len(), "every premade picture is offered");
    let star = p.profiles.picture_win.as_ref().unwrap().hits["premade:star"];
    assert!(Rect::from_min_max(pos2(0.0, 0.0), pos2(W, H)).contains_rect(star), "on the screen: {star:?}");
    click(&ctx, &mut p, star.center());
    assert_eq!(p.profiles.list.get(FIRST).unwrap().picture, "star");
    assert_eq!(profiles::Profiles::load(None).get(FIRST).unwrap().picture, "star", "saved");
    let letter = p.profiles.picture_win.as_ref().unwrap().hits["letter"];
    click(&ctx, &mut p, letter.center());
    assert_eq!(p.profiles.list.get(FIRST).unwrap().picture, "");
    // a picture of one's own: a file that is no picture is refused in the window
    assert!(p.choose_profile_picture(FIRST, &tmp.join("missing.png")).is_err());
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, profiles::UNREADABLE_PICTURE), "{:?}", names(&t));
    let file = picture(&tmp);
    p.choose_profile_picture(FIRST, &file).unwrap();
    let me = p.profiles.list.get(FIRST).unwrap().clone();
    assert_eq!(me.picture, OWN_PICTURE);
    let kept = profiles::picture_file(FIRST);
    assert!(kept.starts_with(&tmp), "beside profiles.json: {kept:?}");
    assert_eq!(image::image_dimensions(&kept).unwrap(), (profiles::PICTURE_PX, profiles::PICTURE_PX), "made square");
    assert!(file.is_file(), "the chosen file is only read");
    assert!(p.profile_texture(&me).is_some());
    let t = settle(&ctx, &mut p);
    assert!(!shows(&t, profiles::UNREADABLE_PICTURE), "the message goes");
    key(&ctx, &mut p, Key::Escape);
    assert!(p.profiles.picture_win.is_none(), "Esc closes it");
    // Who's Listening? still draws every picture
    p.profiles.picker = true;
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Who's Listening?") && shows(&t, "Mika"));
    key(&ctx, &mut p, Key::Escape);
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn profile_button_in_every_theme_228() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _first = FirstAgain;
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-button228-{}", std::process::id()));
    isolate(&tmp);
    let (ctx, mut p) = new_player(&tmp, plain_settings());
    settle(&ctx, &mut p);
    assert!(p.profiles.button.is_none(), "the standard layout reaches profiles from Settings");

    // ---- profiles off: the button offers Your Stats and Use Profiles…
    p.set_style("mainstream");
    let t = settle(&ctx, &mut p);
    let button = p.profiles.button.expect("Mainstream has the profile button");
    assert!(button.right() > W - 40.0 && button.top() < 60.0, "at the top right: {button:?}");
    click(&ctx, &mut p, button.center());
    assert!(p.profiles.menu_hits.iter().all(|(k, _)| *k != "switch"), "no Switch Profile… while they are off");
    let t2 = settle(&ctx, &mut p);
    assert!(shows(&t2, "Use Profiles…"), "{:?}", names(&t2));
    let at = menu_hit(&p, "manage").center();
    click(&ctx, &mut p, at);
    assert_eq!((p.page.clone(), p.settings_group), (Page::Settings, crate::pages::settings_tab_of(PROFILES_GROUP)));
    let _ = t;

    // ---- Mainstream's top bar: Home and the search box in the middle, the profile at the right
    p.set_profiles_on(true);
    p.add_profile("Mika").unwrap();
    p.go(Page::Albums);
    settle(&ctx, &mut p);
    let home = hit(&p.rail.top_hits, "home");
    let search = hit(&p.rail.top_hits, "search");
    let profile = hit(&p.rail.top_hits, "profile");
    let rail = p.rail.rect.unwrap();
    let middle = (rail.right() + W) / 2.0;
    assert!(home.right() < search.left() && search.right() < profile.left(), "{home:?} {search:?} {profile:?}");
    assert!(((home.left() + search.right()) / 2.0 - middle).abs() < 40.0, "in the middle: {home:?} {search:?}");
    assert!(p.rail.hit("search").is_none(), "Search moved from the rail to the top bar");
    click(&ctx, &mut p, home.center());
    assert_eq!(p.page, Page::Library, "Home");
    click(&ctx, &mut p, search.center());
    run(&ctx, &mut p, vec![Event::Text("Blue".into())]);
    assert_eq!(p.search, "Blue");
    p.search.clear();
    // its menu: Your Stats, Switch Profile…, Change Picture…, Manage Profiles
    from_profile_menu(&ctx, &mut p, "stats");
    assert_eq!(p.page, Page::Stats);
    from_profile_menu(&ctx, &mut p, "switch");
    assert!(p.profiles.picker, "Who's Listening?");
    key(&ctx, &mut p, Key::Escape);
    assert!(!p.profiles.picker);
    from_profile_menu(&ctx, &mut p, "picture");
    assert!(p.profiles.picture_win.as_ref().is_some_and(|w| w.id == FIRST), "the profile in use's picture");
    key(&ctx, &mut p, Key::Escape);
    from_profile_menu(&ctx, &mut p, "manage");
    assert_eq!(p.page, Page::Settings);

    // ---- Ethical: at the top left of the sidebar
    p.set_style("ethical");
    settle(&ctx, &mut p);
    let b = p.profiles.button.expect("Ethical has the profile button");
    assert!(b.left() < 40.0 && b.top() < 60.0, "at the top left: {b:?}");
    // the button and the app name fit the layout's sidebar width: the sidebar keeps it, frame
    // after frame (the first build made the panel grow and shrink in turns)
    for _ in 0..3 {
        run(&ctx, &mut p, vec![]);
        let side = p.layout_ui.sidebar_rect.expect("the sidebar");
        assert_eq!(side.width().round() as i64, p.state.layout.sidebar_width, "{side:?}");
    }
    from_profile_menu(&ctx, &mut p, "stats");
    assert_eq!(p.page, Page::Stats);

    // ---- Skin Head: at the top right, next to the search box
    p.set_style("skinhead");
    settle(&ctx, &mut p);
    let b = p.profiles.button.expect("Skin Head has the profile button");
    assert!(b.right() > W - 40.0 && b.top() < 60.0, "at the top right: {b:?}");
    let s = p.skinhead.hits.iter().find(|(k, _)| k == "search").map(|(_, r)| *r).expect("the search box");
    assert!(s.right() <= b.left() && b.left() - s.right() < 30.0, "next to the search box: {s:?} {b:?}");
    from_profile_menu(&ctx, &mut p, "switch");
    assert!(p.profiles.picker);
    key(&ctx, &mut p, Key::Escape);

    // ---- the standard layout: none (Settings → Profiles and Your Stats are there)
    p.set_style("standard");
    settle(&ctx, &mut p);
    assert!(p.profiles.button.is_none());
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

fn song(dir: &Path, n: usize, title: &str, album: &str) -> String {
    std::fs::create_dir_all(dir.join(album)).unwrap();
    let out = dir.join(album).join(format!("{title}.flac")).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=20", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Ben Brook".to_string(), format!("album={album}")];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(std::process::Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

#[test]
fn mainstream_now_playing_view_and_theme_clicks_228() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _first = FirstAgain;
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-nowview228-{}", std::process::id()));
    isolate(&tmp);
    let music = tmp.join("Music");
    let files = vec![song(&music, 0, "Blue Moon", "Breeze"), song(&music, 1, "Cold Rain", "Breeze")];
    std::fs::write(Path::new(&files[0]).with_extension("lrc"), "[00:00.00]First line of the moon\n[00:08.00]Second line of the moon\n").unwrap();
    let mut cfg = plain_settings();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    let (ctx, mut p) = new_player(&tmp, cfg);
    let t0 = Instant::now();
    while !(p.lib.tracks.len() == 2 && !p.library_updating()) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for the library");
        run(&ctx, &mut p, vec![]);
        std::thread::sleep(Duration::from_millis(20));
    }
    p.set_style("mainstream");
    settle(&ctx, &mut p);
    assert!(p.now_panel.rect.is_none(), "nothing plays: no Now Playing view");

    // ---- a song plays: the view at the right of the page
    let breeze = p.lib.album_of(&files[0]).unwrap().key.clone();
    p.go(Page::Album(breeze.clone()));
    p.play_list(files.clone(), Some(&files[0]), "Breeze");
    p.go(Page::Library);
    let t = settle(&ctx, &mut p);
    let panel = p.now_panel.rect.expect("the Now Playing view");
    assert!(panel.right() > W - 2.0 && (panel.width() - crate::nowpanel::WIDTH).abs() < 1.5, "{panel:?}");
    for s in ["Breeze", "Blue Moon", "Ben Brook", "Lyrics", "First line of the moon", "Next in Queue", "Cold Rain", "Open Queue", "Playback info"] {
        assert!(t.iter().any(|(x, r)| x == s && panel.contains(r.center())), "{s} in the view: {:?}", names(&t));
    }
    let top = hit(&p.rail.top_hits, "profile");
    assert!(top.right() < panel.left(), "the top bar ends where the view begins");
    let h = |p: &Player, k: &str| p.now_panel.hit(k).unwrap_or_else(|| panic!("{k} in the view"));
    // Like, the title's album, Open Queue
    let at = h(&p, "like").center();
    click(&ctx, &mut p, at);
    assert!(p.state.is_liked(&files[0]));
    let at = h(&p, "title").center();
    click(&ctx, &mut p, at);
    assert_eq!(p.page, Page::Album(breeze.clone()));
    let t = settle(&ctx, &mut p);
    let open = t.iter().find(|(s, r)| s == "Open Queue" && panel.contains(r.center())).unwrap().1.center();
    click(&ctx, &mut p, open);
    assert!(p.show_up_next, "Up Next is shown");
    p.show_up_next = false;
    // Full screen from the view, Esc back
    let at = h(&p, "full_screen").center();
    click(&ctx, &mut p, at);
    assert!(p.full_screen.is_some());
    key(&ctx, &mut p, Key::Escape);
    assert!(p.full_screen.is_none());
    settle(&ctx, &mut p);
    // Hide; the playback bar's Now Playing View shows it again
    let at = h(&p, "hide").center();
    click(&ctx, &mut p, at);
    assert!(p.now_panel.hidden && p.now_panel.rect.is_none());
    let bar = p.fs_buttons.now_panel.expect("the playback bar's Now Playing View");
    click(&ctx, &mut p, bar.center());
    assert!(!p.now_panel.hidden && p.now_panel.rect.is_some());
    // the other layouts have no such view (Now Playing and full screen are there)
    p.set_style("standard");
    settle(&ctx, &mut p);
    assert!(p.now_panel.rect.is_none());

    // ---- a theme clicked brings its layout; the user's own themes keep the layout
    p.pick_theme("Ethical");
    assert!(p.state.layout.ethical() && p.scanner.cfg.theme == "Ethical");
    p.pick_theme("Skin Head");
    assert!(p.state.layout.skinhead() && p.scanner.cfg.theme == "Skin Head");
    p.pick_theme("Mainstream");
    assert!(p.state.layout.mainstream() && p.scanner.cfg.theme == "Mainstream");
    p.custom_themes.push(realhires::themes::Theme { name: "My Night".into(), ..realhires::themes::builtin("Dark").unwrap() });
    p.themes_changed();
    p.pick_theme("My Night");
    assert!(p.state.layout.mainstream() && p.scanner.cfg.theme == "My Night", "an own theme keeps the layout");
    p.pick_theme("Light");
    assert_eq!((p.state.layout.style.as_str(), p.scanner.cfg.theme.as_str()), ("standard", "Light"));
    p.pick_theme(realhires::themes::SYSTEM);
    assert_eq!(p.state.layout.style, "standard");
    // the layout's other choices stay
    p.change_layout("bar", realhires::json::Value::Str("top".into()));
    p.pick_theme("Dark");
    assert_eq!(p.state.layout.bar, "top");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}
