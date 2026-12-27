//! Android 1.17 (issue #140): an add-on made for a phone too (the tests; `Manifest::phone`), the
//! user's ask of 2026-12-27 "Smartphone itself can use karaoke, sing song", headlessly in the
//! window of a phone (412 x 915, 40 points of it under the status bar and 24 under the phone's
//! own buttons) with the test add-ons "Test Pocket", made for one, and "Test Echo", which is not.
//!
//! * The Library page has its entry, and not the other's; no menu has a line of either.
//! * Its screen gets the place between the bars and draws on under them. The back gesture closes
//!   what is open on it first (`Stage::back`), then the screen; the display stays on while the
//!   picture asks for it, also when nothing plays.
//! * It may ask for the microphone once, and again when the user wants it.
//! * A song of a computer's library has the lyrics that computer has (`song_data`); when they
//!   cannot be asked for, the add-on is told why; back in the phone's own library that ends.

use egui::{pos2, vec2, Event, Key, PointerButton, Rect};
use realhires::addons::{self as a, Status};
use realhires::addonstage::Shape;
use realhires::connlib::Data;
use realhires::i18n;
use realhires::json::Value;
use realhires::lyrics::sidecar;
use realhires::musiclib::Track;
use realhires::netshare::{self, Library, Titles};
use realhires::playerstate::PlayerState;
use realhires::remote::{self, Hub, Offer};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::addons256::quoted;
use crate::phonelibrary253::{free_udp_port, isolate, pair, phone, serve, song, W};
use crate::player::{Page, Player};

const H: f32 = 915.0;
const ABOVE: f32 = 40.0;
const BELOW: f32 = 24.0;
const ID: &str = "test.pocket";

/// A frame of the phone: its texts, and the coloured areas with the part of the window each may
/// be seen in.
fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> (Vec<(String, Rect)>, Vec<(Rect, Rect)>) {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut (Vec<(String, Rect)>, Vec<(Rect, Rect)>)) {
        match shape {
            egui::Shape::Text(t) => out.0.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Rect(r) => out.1.push((r.rect, clip)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let kept = egui::epaint::MarginF32 { left: 0.0, right: 0.0, top: ABOVE, bottom: BELOW };
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), safe_area_insets: Some(egui::SafeAreaInsets(kept)), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut seen = (vec![], vec![]);
    out.shapes.iter().for_each(|s| walk(&s.shape, s.clip_rect, &mut seen));
    out.drop_without_applying_deltas();
    seen
}

fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..5 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![]).0
}

fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&mut Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(90), "timed out waiting for {what}: {:?}", run(ctx, p, vec![]).0.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>());
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn tap(ctx: &egui::Context, p: &mut Player, at: egui::Pos2) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        run(ctx, p, vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    run(ctx, p, vec![Event::PointerGone]);
}

/// The phone's back gesture.
fn back(ctx: &egui::Context, p: &mut Player) {
    for pressed in [true, false] {
        run(ctx, p, vec![Event::Key { key: Key::BrowserBack, physical_key: None, pressed, repeat: false, modifiers: Default::default() }]);
    }
}

/// Where the text stands, when it is shown.
fn at(t: &[(String, Rect)], text: &str) -> Option<Rect> {
    t.iter().rev().find(|(x, _)| x == text).map(|x| x.1)
}

/// The screen's picture has this text.
fn says(p: &Player, what: &str) -> bool {
    let shown = p.addons.stage.as_ref().and_then(|s| s.shown.as_ref());
    shown.is_some_and(|s| s.shapes.iter().any(|s| matches!(s, Shape::Text { text, .. } if text.contains(what))))
}

fn button(ctx: &egui::Context, p: &mut Player, key: &str) {
    let at = p.addons.stage.as_ref().unwrap().hands.rects[key].center();
    tap(ctx, p, at);
}

/// The phone with both add-ons running, and what the microphone was asked for.
fn with_add_ons(ctx: &egui::Context, tmp: &std::path::Path) -> Option<(Player, Track, Arc<Mutex<Vec<Option<bool>>>>)> {
    let built = a::test_addons::build(&tmp.join("built"))?;
    let (mut p, own) = phone(ctx, tmp);
    p.addons.phone = true;
    let asked = Arc::new(Mutex::new(vec![]));
    let heard = asked.clone();
    // (Android's answer: no, until the user wants it)
    p.addons.list.bridge.set_microphone(Arc::new(move |ask| {
        let mut all = heard.lock().unwrap();
        all.push(ask);
        all.contains(&Some(true))
    }));
    for kind in ["pocket", "good"] {
        let manifest = a::probe_here(&built[kind]).unwrap();
        p.addons.list.install(&built[kind], manifest).unwrap();
    }
    run_until(ctx, &mut p, "the start", |p| [ID, "test.echo"].iter().all(|id| p.addons.list.status(id) == Status::Running));
    Some((p, own, asked))
}

#[test]
fn an_add_on_made_for_a_phone_opens_its_screen_there_117() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-addonphone117a-{}", std::process::id()));
    isolate(&tmp);
    let ctx = egui::Context::default();
    let Some((mut p, own, asked)) = with_add_ons(&ctx, &tmp) else { return };

    // ---- the Library page: its entry opens its screen
    p.go(Page::Library);
    let t = settle(&ctx, &mut p);
    let entry = at(&t, "Test Pocket").unwrap_or_else(|| panic!("its entry: {t:?}"));
    assert!(at(&t, "Test Echo").is_none(), "{t:?}");
    tap(&ctx, &mut p, entry.center());
    // (between the phone's bars)
    run_until(&ctx, &mut p, "its screen", |p| says(p, &format!("{W:.0} by {:.0}, back 0", H - ABOVE - BELOW)));
    let (t, areas) = run(&ctx, &mut p, vec![]);
    let first = at(&t, "microphone refused").expect("the microphone");
    assert!(first.top() > ABOVE + 60.0, "its picture begins under the status bar: {first:?}");
    let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H));
    assert!(areas.iter().any(|(r, clip)| r.contains_rect(whole) && *clip == whole && r.left() < -200.0), "its colour goes on under the bars: {areas:?}");

    // ---- the microphone: asked for once with each picture, and again by a button
    assert!(asked.lock().unwrap().iter().all(|a| *a == Some(false)) && !asked.lock().unwrap().is_empty());
    button(&ctx, &mut p, "allow");
    run_until(&ctx, &mut p, "the permission", |p| says(p, "microphone allowed"));

    // ---- the back gesture: the sheet first, then the screen; the display stays on with the sheet
    assert!(!p.addons.awake.is_on());
    button(&ctx, &mut p, "sheet");
    run_until(&ctx, &mut p, "the sheet", |p| says(p, "The sheet"));
    settle(&ctx, &mut p);
    assert!(p.addons.awake.is_on(), "while nothing plays, too");
    back(&ctx, &mut p);
    run_until(&ctx, &mut p, "the sheet closed", |p| says(p, "back 1") && !says(p, "The sheet"));
    settle(&ctx, &mut p);
    assert!(!p.addons.awake.is_on());
    back(&ctx, &mut p);
    let t = settle(&ctx, &mut p);
    assert!(p.addons.stage.is_none() && p.page == Page::Library && at(&t, "Test Pocket").is_some(), "{t:?}");

    // ---- its place in the settings has a button for its screen, and says nothing of menus or of a
    // remote, which a phone does not have
    p.settings_group = crate::pages::settings_tab_of(crate::pages::ADDONS_GROUP);
    p.phone.settings_tab = true;
    p.go(Page::Settings);
    let t = settle(&ctx, &mut p);
    assert!(at(&t, "Open its screen").is_some(), "{t:?}");
    assert!(!t.iter().any(|(text, _)| text.starts_with("In the menus") || text.starts_with("Can be worked from")), "{t:?}");

    // ---- no menu of a phone has a line of an add-on
    p.play_list(vec![own.path.clone()], None, "");
    run_until(&ctx, &mut p, "the song", |p| p.now.as_ref().is_some_and(|n| n.active));
    p.toggle_full_screen();
    settle(&ctx, &mut p);
    let more = p.full_screen.as_ref().and_then(|f| f.hits.buttons.iter().find(|b| b.0 == "more")).expect("⋯").1.center();
    tap(&ctx, &mut p, more);
    let t = settle(&ctx, &mut p);
    assert!(at(&t, "Pin to Home").is_some() && at(&t, "Sing this").is_none() && at(&t, "Count the songs").is_none(), "{t:?}");
    tap(&ctx, &mut p, more);
    settle(&ctx, &mut p);

    // ---- over the full-screen player, whose place a finger does not move while the screen lies on it
    p.open_addon_stage(ID);
    run_until(&ctx, &mut p, "its screen again", |p| says(p, "words: "));
    let (from, to) = (pos2(200.0, 400.0), pos2(200.0, 700.0));
    run(&ctx, &mut p, vec![Event::PointerMoved(from), Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
    for i in 1..=6 {
        run(&ctx, &mut p, vec![Event::PointerMoved(from + (to - from) * (i as f32 / 6.0))]);
    }
    assert_eq!(ctx.layer_transform_to_global(egui::LayerId::background()).unwrap_or_default().translation, vec2(0.0, 0.0));
    run(&ctx, &mut p, vec![Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }, Event::PointerGone]);
    settle(&ctx, &mut p);
    assert!(p.addons.stage.is_some() && p.full_screen.is_some());
    button(&ctx, &mut p, "leave");
    run_until(&ctx, &mut p, "its own button", |p| p.addons.stage.is_none());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn an_add_on_sings_the_songs_of_a_computer_on_a_phone_117() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-addonphone117b-{}", std::process::id()));
    isolate(&tmp);
    let songs: Vec<Track> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 60)).collect();
    std::fs::write(sidecar(&songs[0].path, ".lrc"), "[00:00.50]Far words\n").unwrap();
    let media = netshare::Server::start(
        netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("pocket-media"), covers: Some(tmp.join("pc-covers")) },
        Library::new(&songs, &[], &Titles::default()),
    )
    .unwrap();
    let hub = Hub::new("Office PC", vec![]);
    hub.set_songs(remote::Songs::new(&songs));
    hub.set_offer(Some(Offer { generation: 1, media_port: media.port, data: Data::of(&PlayerState::default()), history: None, ..Default::default() }));
    let server = serve(&hub, 0, &tmp);
    let link = pair(&hub, &server);
    let location = link.location.clone();
    let ctx = egui::Context::default();
    let Some((mut p, own, _)) = with_add_ons(&ctx, &tmp) else { return };
    std::fs::write(sidecar(&own.path, ".lrc"), "[00:00.50]Near words\n").unwrap();
    p.state.remote_links = vec![link];
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the computer's library", |p| p.connlib.is_connected() && p.lib.tracks.len() == 2);
    let far = |p: &Player, title: &str| p.lib.tracks.iter().find(|x| x.title == title).unwrap().path.clone();
    let (one, two) = (far(&p, "One"), far(&p, "Two"));

    p.addons.list.command_of(ID, "sing", Value::Null, vec![a::path_json(&one)]);
    run_until(&ctx, &mut p, "the computer's lyrics", |p| says(p, "Far words"));
    assert_eq!(p.now.as_ref().map(|n| n.path.clone()), Some(one));
    p.addons.list.command_of(ID, "sing", Value::Null, vec![a::path_json(&two)]);
    run_until(&ctx, &mut p, "a song without lyrics", |p| says(p, "words: ") && !says(p, "Far words"));
    let bridge = p.addons.list.bridge.clone();
    let asks = |path: &str| bridge.answer(ID, &format!(r#"{{"call": "song_data", "path": {}}}"#, quoted(path)));
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
    assert_eq!((text(&asks(&two), "lyrics"), text(&asks(&two), "lyrics_error")), (Some(String::new()), None));
    assert_eq!(text(&asks(&own.path), "lyrics").as_deref(), Some("[00:00.50]Near words\n"), "the phone's own songs as before");

    // ---- the computer cannot be asked: why, instead of "no lyrics"
    drop(server);
    let answer = asks(&two);
    assert!(text(&answer, "lyrics").as_deref() == Some("") && text(&answer, "lyrics_error").is_some_and(|e| !e.is_empty()), "{answer:?}");

    // ---- back in the phone's own library nobody is asked any more
    p.close_addon_stage();
    p.disconnect_library();
    settle(&ctx, &mut p);
    assert_eq!(text(&asks(&two), "lyrics_error"), None);
    let _ = std::fs::remove_dir_all(&tmp);
}
