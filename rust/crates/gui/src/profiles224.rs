//! 2.24 (issue #13 item 8): profiles over one library (`profilewin.rs`; the tests, Rust app
//! only), headlessly in a 1024 x 768 window like the CI runners' screens: off until Settings →
//! Profiles turns them on, the data there was becomes the first profile, Add Profile… and a
//! name already in use, Use (the app starts again for the profile: its own likes, playlists,
//! plays and theme, the first profile's untouched), back to the first, Who's Listening? at the
//! next start (a tile chooses, Esc keeps the profile in use), turning profiles off (back to
//! the first profile, the others kept), Delete… (its folder and plays go), and Japanese.
//! 2.64: Who's Listening? fills the window, whatever its size and however many profiles.

use egui::{pos2, vec2, Event, Key, PointerButton, Pos2, Rect};
use realhires::musiclib::{self, Library, Track};
use realhires::playerstate::{self, PlayerState};
use realhires::profiles::{Profiles, FIRST};
use realhires::settings::{self, Settings};
use realhires::i18n;

use crate::pages::PROFILES_GROUP;
use crate::player::{NameAction, Page, Player};
use crate::profilewin::switched;

const W: f32 = 1024.0;
const H: f32 = 768.0;

type Texts = Vec<(String, Rect)>;

fn isolate(tmp: &std::path::Path) {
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
}

fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Texts {
    run_in(ctx, p, vec2(W, H), events)
}

/// A frame of a window of `size`.
fn run_in(ctx: &egui::Context, p: &mut Player, size: egui::Vec2, events: Vec<Event>) -> Texts {
    fn walk(shape: &egui::Shape, out: &mut Texts) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), events, ..Default::default() };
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
    run(ctx, p, vec![Event::PointerMoved(pos2(W / 2.0, 6.0))]);
    settle(ctx, p);
}

fn key(ctx: &egui::Context, p: &mut Player, k: Key) {
    for pressed in [true, false] {
        run(ctx, p, vec![Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    }
    settle(ctx, p);
}

/// Every place `text` is shown, top to bottom.
fn all(texts: &Texts, text: &str) -> Vec<Rect> {
    let mut v: Vec<Rect> = texts.iter().filter(|(t, _)| t == text).map(|(_, r)| *r).collect();
    v.sort_by(|a, b| a.top().total_cmp(&b.top()));
    v
}

fn at(texts: &Texts, text: &str) -> Pos2 {
    all(texts, text).first().map(|r| r.center()).unwrap_or_else(|| panic!("{text:?} is not shown: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()))
}

fn has(texts: &Texts, part: &str) -> bool {
    texts.iter().any(|(t, _)| t.contains(part))
}

fn track(path: &str) -> Track {
    Track { path: path.into(), title: "Song".into(), artist: "Ann".into(), duration: 200.0, ..Default::default() }
}

fn plays(p: &Player) -> Vec<String> {
    p.history.as_ref().unwrap().plays(0.0, None).into_iter().map(|x| x.path).collect()
}

fn open_profiles_page(ctx: &egui::Context, p: &mut Player) -> Texts {
    p.settings_group = crate::pages::settings_tab_of(PROFILES_GROUP);
    p.go(Page::Settings);
    settle(ctx, p)
}

/// The profile in use is process-wide: the first again when the test ends, passed or not.
struct FirstAgain;

impl Drop for FirstAgain {
    fn drop(&mut self) {
        realhires::profiles::set_active(FIRST);
    }
}

#[test]
fn profiles_224_own_likes_history_settings_and_whos_listening() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _first = FirstAgain;
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-profiles224-{}", std::process::id()));
    isolate(&tmp);
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    cfg.theme = "Light".into();
    settings::save(&cfg, None).unwrap();
    // what the user has before profiles: a like, a playlist and a play
    let mut st = PlayerState::default();
    st.set_liked("/m/a.flac", true);
    st.create_playlist("Mine", &["/m/a.flac".to_string()], 1.0);
    playerstate::save(&st, None).unwrap();
    assert!(Library::open(None).unwrap().add_play(&track("/m/a.flac"), 1000.0, 100.0));
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    assert!(!p.profiles.picker && !p.profiles.list.enabled, "off until turned on");
    assert_eq!(p.profile_in_use(), FIRST);

    // ---- Settings → Profiles → Use profiles: the data there is becomes the first profile
    let t = open_profiles_page(&ctx, &mut p);
    assert!(has(&t, "Profiles let everyone who uses this computer"));
    click(&ctx, &mut p, at(&t, "Use profiles"));
    assert!(p.profiles.list.enabled && p.profiles.list.profiles.len() == 1);
    assert!(Profiles::load(None).enabled, "saved at once");
    assert!(p.state.is_liked("/m/a.flac") && p.state.playlists.len() == 1, "nothing changes for the first profile");
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "In use · the first profile"));

    // ---- Add Profile…
    click(&ctx, &mut p, at(&t, "Add Profile…"));
    assert!(p.name_dialog.is_some());
    run(&ctx, &mut p, vec![Event::Text("Mika".into())]);
    let t = settle(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "OK"));
    assert!(p.name_dialog.is_none());
    assert_eq!(p.profiles.list.profiles.len(), 2);
    let mika = p.profiles.list.profiles[1].id.clone();
    assert_eq!(p.profiles.list.profiles[1].name, "Mika");
    assert_eq!(p.apply_name(NameAction::NewProfile, "MIKA"), Err("There is already a profile called “MIKA”.".into()));
    assert_eq!(p.profile_in_use(), FIRST, "adding does not switch");

    // ---- Use: the app starts again for Mika, with nothing of the first profile's
    let t = settle(&ctx, &mut p);
    assert_eq!(all(&t, "Use").len(), 1, "Use only beside the profiles not in use");
    click(&ctx, &mut p, at(&t, "Use"));
    assert_eq!(p.profiles.switch_to.as_deref(), Some(mika.as_str()));
    p = switched(p, &ctx);
    assert_eq!(p.profile_in_use(), mika);
    assert!(p.profiles.switch_to.is_none() && !p.profiles.picker);
    assert!(p.state.liked.is_empty() && p.state.playlists.is_empty(), "Mika's own likes and playlists: none yet");
    assert!(plays(&p).is_empty(), "nor plays");
    assert_eq!(p.scanner.cfg.theme, "Light", "a new profile starts with the look it was made with");
    p.change_settings(|c| c.theme = "Dark".into());
    p.state.set_liked("/m/b.flac", true);
    p.save_state();
    assert!(p.history.as_ref().unwrap().add_play(&track("/m/b.flac"), 2000.0, 100.0));
    assert!(tmp.join("profiles").join(&mika).join("player.json").is_file(), "its own folder");
    assert_eq!(playerstate::load(None).liked, ["/m/a.flac"], "the first profile's player.json is untouched");

    // ---- back to the first profile: its likes, playlist, plays and theme
    p.switch_profile(FIRST);
    p = switched(p, &ctx);
    assert_eq!(p.profile_in_use(), FIRST);
    assert_eq!((p.state.liked.clone(), p.state.playlists.len()), (vec!["/m/a.flac".to_string()], 1));
    assert_eq!(plays(&p), ["/m/a.flac"]);
    assert_eq!(p.scanner.cfg.theme, "Light");
    assert_eq!(settings::load(None).theme, "Light", "settings.json has the personal settings of the profile in use");

    // ---- the next start: Who's Listening?, where a tile chooses
    p.on_exit();
    drop(p);
    let mut p = Player::new(&ctx, settings::load(None), vec![]);
    assert!(p.profiles.picker, "asked at every start while profiles are on");
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Who's Listening?") && has(&t, "Mika") && has(&t, "Add Profile"));
    let tile = p.profiles.tiles.iter().find(|(id, _)| *id == mika).map(|(_, r)| *r).expect("Mika's tile");
    click(&ctx, &mut p, tile.center());
    assert_eq!(p.profiles.switch_to.as_deref(), Some(mika.as_str()));
    p = switched(p, &ctx);
    assert_eq!(p.scanner.cfg.theme, "Dark", "Mika's own theme");
    assert!(p.state.is_liked("/m/b.flac") && !p.state.is_liked("/m/a.flac"));
    assert_eq!(plays(&p), ["/m/b.flac"]);
    // Switch Profile… opens it again; Esc keeps the profile in use
    let t = open_profiles_page(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "Switch Profile…"));
    assert!(p.profiles.picker);
    key(&ctx, &mut p, Key::Escape);
    assert!(!p.profiles.picker && p.profiles.switch_to.is_none());
    assert_eq!(p.profile_in_use(), mika);

    // ---- off: back to the first profile, the others kept; on again: no question until the next start
    let t = settle(&ctx, &mut p);
    click(&ctx, &mut p, at(&t, "Use profiles"));
    assert_eq!(p.profiles.switch_to.as_deref(), Some(FIRST));
    p = switched(p, &ctx);
    assert_eq!((p.profile_in_use(), p.profiles.list.enabled), (FIRST.to_string(), false));
    assert_eq!(p.profiles.list.profiles.len(), 2, "the other profiles are kept");
    assert_eq!(p.scanner.cfg.theme, "Light");
    let t = open_profiles_page(&ctx, &mut p);
    assert!(has(&t, "Profiles are off"));
    click(&ctx, &mut p, at(&t, "Use profiles"));
    assert!(p.profiles.list.enabled && !p.profiles.picker);

    // ---- Delete…: never the first profile; Mika's folder and plays go, the first's stay
    let t = settle(&ctx, &mut p);
    let deletes = all(&t, "Delete…");
    assert_eq!(deletes.len(), 2);
    click(&ctx, &mut p, deletes[0].center());
    assert!(p.confirm.is_none(), "the first profile cannot be deleted");
    click(&ctx, &mut p, deletes[1].center());
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Delete the profile “Mika”?"));
    click(&ctx, &mut p, at(&t, "Delete"));
    assert_eq!(p.profiles.list.profiles.len(), 1);
    assert!(!tmp.join("profiles").join(&mika).exists());
    let rows: i64 = Library::open(None).unwrap().connection().query_row("SELECT COUNT(*) FROM plays", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 1, "only the first profile's play is left");
    assert_eq!(plays(&p), ["/m/a.flac"]);

    // ---- Japanese
    i18n::set_thread_language("ja");
    let t = open_profiles_page(&ctx, &mut p);
    for text in ["プロフィール", "プロフィールを使う", "プロフィールを追加…", "プロフィールを切り替え…"] {
        assert!(has(&t, text), "{text:?}: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    }
    p.profiles.picker = true;
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "誰が聴いていますか？"));
    i18n::set_thread_language("en");
    p.profiles.picker = false;
    p.on_exit();
    drop(p);
    std::env::remove_var(realhires::recap::RECAPS_ENV);
    realhires::profiles::set_active(FIRST);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.64 (the user's ask of 2026-12-28, "Use full size for selecting profiles").
#[test]
fn whos_listening_fills_the_window_264() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _first = FirstAgain;
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-profiles264-{}", std::process::id()));
    isolate(&tmp);
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    p.set_profiles_on(true);
    p.add_profile("Mika").unwrap();
    p.go(Page::Settings);
    settle(&ctx, &mut p);

    // it covers the page, and nothing of that can be clicked
    p.profiles.picker = true;
    let top = |ctx: &egui::Context, at: Pos2| ctx.layer_id_at(at).map(|l| l.order);
    settle(&ctx, &mut p);
    for at in [pos2(3.0, 3.0), pos2(W - 3.0, 3.0), pos2(3.0, H - 3.0), pos2(W - 3.0, H - 3.0), pos2(W / 2.0, H / 2.0)] {
        assert_eq!(top(&ctx, at), Some(egui::Order::Middle), "covered at {at:?}");
    }
    let page = p.page.clone();
    click(&ctx, &mut p, pos2(60.0, 200.0)); // (the sidebar is under it)
    assert!(p.profiles.picker && p.page == page, "a click beside the pictures does nothing");

    // Add Profile's name is asked over it, and Esc there leaves the page open
    let add = p.profiles.tiles.iter().find(|(id, _)| id.is_empty()).map(|(_, r)| *r).expect("Add Profile");
    click(&ctx, &mut p, add.center());
    assert!(p.name_dialog.is_some());
    click(&ctx, &mut p, pos2(60.0, H - 60.0));
    let t = settle(&ctx, &mut p);
    assert_eq!(ctx.layer_id_at(at(&t, "OK")).map(|l| l.id), Some(egui::Id::new("player-name-dialog")), "still over the page");
    click(&ctx, &mut p, at(&t, "Cancel"));
    assert!(p.name_dialog.is_none() && p.profiles.picker);

    // every size of the window, two profiles and as many as there can be: all of it is seen
    // without scrolling, in the middle, in rows that differ by one picture at most, and the
    // pictures grow with the window
    let mut widths = vec![];
    for many in [false, true] {
        while many && p.profiles.list.profiles.len() < realhires::profiles::MAX_PROFILES {
            p.add_profile(&format!("Listener {}", p.profiles.list.profiles.len())).unwrap();
        }
        for size in [vec2(980.0, 620.0), vec2(1280.0, 840.0), vec2(2560.0, 1440.0)] {
            for _ in 0..5 {
                run_in(&ctx, &mut p, size, vec![]);
            }
            let t = run_in(&ctx, &mut p, size, vec![]);
            let tiles: Vec<Rect> = p.profiles.tiles.iter().map(|(_, r)| *r).collect();
            assert_eq!(tiles.len(), if many { 12 } else { 3 }, "the profiles and Add Profile while there is room");
            let window = Rect::from_min_size(pos2(0.0, 0.0), size);
            let title = all(&t, "Who's Listening?")[0];
            let manage = all(&t, "Manage Profiles").into_iter().find(|r| r.top() > title.bottom()).expect("Manage Profiles");
            assert!(tiles.iter().chain([&title, &manage]).all(|r| window.contains_rect(*r)), "{size:?}: {tiles:?} {manage:?}");
            let block = tiles.iter().copied().fold(title.union(manage), Rect::union);
            assert!((block.center() - window.center()).length() < 12.0, "{size:?}: in the middle: {block:?}");
            let mut rows: Vec<(i32, Vec<Rect>)> = vec![];
            for r in &tiles {
                match rows.iter_mut().find(|(y, _)| *y == r.top() as i32) {
                    Some((_, row)) => row.push(*r),
                    None => rows.push((r.top() as i32, vec![*r])),
                }
            }
            for (_, row) in &rows {
                let row = row.iter().copied().reduce(Rect::union).unwrap();
                assert!((row.center().x - window.center().x).abs() < 1.0, "{size:?}: a row in the middle: {row:?}");
            }
            let lens: Vec<usize> = rows.iter().map(|(_, r)| r.len()).collect();
            assert!(lens.iter().max().unwrap() - lens.iter().min().unwrap() <= 1, "{lens:?}");
            assert!(tiles[0].width() > 116.0, "larger than in the small window before: {:?}", tiles[0]);
            widths.push(tiles[0].width());
        }
    }
    assert!(widths[0] < widths[1] && widths[1] < widths[2] && widths[3] < widths[5], "{widths:?}");
    drop(p);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// 2.64.1 (the user's report of 2026-12-28, "Why so skewed, is it a bug?"): on Settings →
/// Profiles the texts beside a picture stood in a column as narrow as the profile's name.
#[test]
fn profile_texts_have_the_room_they_need_2641() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let _first = FirstAgain;
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-profiles2641-{}", std::process::id()));
    isolate(&tmp);
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    p.set_profiles_on(true);
    p.profiles.list.profiles[0].name = "ka1t0".into();
    let long = "Someone whose name is as long as can be!";
    assert_eq!(long.len(), realhires::profiles::MAX_NAME);
    for profiles in [1, 2] {
        if profiles == 2 {
            p.add_profile(long).unwrap();
        }
        for size in [vec2(980.0, 620.0), vec2(1280.0, 840.0), vec2(2560.0, 1440.0)] {
            open_profiles_page(&ctx, &mut p);
            for _ in 0..5 {
                run_in(&ctx, &mut p, size, vec![]);
            }
            let t = run_in(&ctx, &mut p, size, vec![]);
            let line = all(&t, "Use profiles")[0].height();
            let mut texts = [all(&t, "In use · the first profile"), all(&t, "Nothing played yet")].concat();
            assert_eq!(texts.len(), 1 + profiles, "{size:?}: {t:?}");
            // each in one line, and the buttons to the right of all of them, in the window; in the
            // smallest window a very long name takes two lines, and the buttons may too
            let small = size.x < 1000.0;
            for r in &texts {
                assert!(r.height() < 1.5 * line, "{size:?}: one line: {r:?}");
            }
            if profiles == 2 {
                let name = *all(&t, long).last().unwrap();
                assert!(small || name.height() < 1.5 * line, "{size:?}: one line: {name:?}");
                texts.push(name);
            }
            let right = texts.iter().map(|r| r.right()).fold(0.0, f32::max);
            for button in ["Stats…", "Picture…", "Rename…", "Delete…"] {
                let shown = all(&t, button);
                assert_eq!(shown.len(), profiles, "{button}");
                assert!(shown.iter().all(|r| r.left() > right && r.right() < size.x), "{size:?}: {button} {shown:?}, texts to {right}");
            }
            let tops: Vec<i32> = ["Stats…", "Delete…"].iter().map(|b| all(&t, b)[0].center().y as i32).collect();
            assert!(small || (tops[0] - tops[1]).abs() <= 1, "{size:?}: the buttons in one line: {tops:?}");
        }
    }

    std::env::remove_var(realhires::recap::RECAPS_ENV);
    let _ = std::fs::remove_dir_all(&tmp);
}
