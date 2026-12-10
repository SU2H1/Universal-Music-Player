//! 2.24 (issue #13 item 8): profiles over one library (`profilewin.rs`; the tests, Rust app
//! only), headlessly in a 1024 x 768 window like the CI runners' screens: off until Settings →
//! Profiles turns them on, the data there was becomes the first profile, Add Profile… and a
//! name already in use, Use (the app starts again for the profile: its own likes, playlists,
//! plays and theme, the first profile's untouched), back to the first, Who's Listening? at the
//! next start (a tile chooses, Esc keeps the profile in use), turning profiles off (back to
//! the first profile, the others kept), Delete… (its folder and plays go), and Japanese.

use egui::{pos2, vec2, Event, Key, PointerButton, Pos2, Rect};
use realhires::musiclib::{self, Library, Track};
use realhires::playerstate::{self, PlayerState};
use realhires::profiles::{Profiles, FIRST};
use realhires::settings::{self, Settings};
use realhires::i18n;

use crate::pages::{settings_groups, PROFILES_GROUP};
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
    p.settings_group = settings_groups().position(|g| g == PROFILES_GROUP).unwrap();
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
