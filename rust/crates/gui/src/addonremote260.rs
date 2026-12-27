//! 2.60 (issue #140): the remote of an add-on (the tests, Rust app only; `addonremote.rs`),
//! headlessly, with the test add-on "Test Remote" and everything on 127.0.0.1.
//!
//! * A phone (412 x 915) reaches it from the computer's page, from the computer's ⋯ on the Network
//!   page and from the Library page while its library is in use. What is tapped, typed, slid and
//!   scrolled reaches the add-on there; covers come from there; what it says for a moment is
//!   shown. While the computer does not answer the last picture stays with a word over it, and an
//!   add-on that was switched off says so. Another library coming into use leaves the page alone.
//! * Another computer (1024 x 768) has it on that player's page, with Back in the picture's bar.
//! * The player that is worked: the device opens and closes the add-on's screen there, has a song
//!   played, and hears of a jump at once.

use egui::{pos2, vec2, Event, MouseWheelUnit, PointerButton, TouchPhase};
use realhires::addonremote::{Ask, NOT_THERE};
use realhires::addons::{self as a, Addons, Status as Runs};
use realhires::addonstage::Shape;
use realhires::addonwindow::input_json;
use realhires::connlib::Data;
use realhires::musiclib::Track;
use realhires::netshare::{self, Library, Titles};
use realhires::playerstate::PlayerState;
use realhires::remote::{self, Hub, Offer, Status};
use realhires::settings::Settings;
use realhires::{i18n, netshare::song_hash};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::addonremote::addon_key;
use crate::addons27::add_ons_page;
use crate::link255::{click, computer, desk, desk_until, firewall};
use crate::phonelibrary253::{at, free_udp_port, hit, isolate, pair, phone, run, run_until, serve, settle, shows, song, tap, tap_hit, tap_row, type_into, W};
use crate::player::{Page, Player};
use crate::remotectl::remote_key;

const ID: &str = "test.remote";

/// The add-on running in a player of its own, and that player's hub.
fn far(tmp: &Path, built: &str, songs: &[Track]) -> (Addons, Arc<Hub>) {
    let mut addons = Addons::open(&tmp.join("pc-addons"));
    let manifest = a::probe_here(built).unwrap();
    addons.install(built, manifest).unwrap();
    running(&mut addons);
    let hub = Hub::new("Office PC (Universal Music Player)", vec![]);
    hub.set_songs(remote::Songs::new(songs));
    hub.set_status(Status { name: "Office PC (Universal Music Player)".into(), volume: 0.5, ..Default::default() });
    hub.set_addons(addons.bridge.clone());
    (addons, hub)
}

fn running(addons: &mut Addons) {
    let t0 = Instant::now();
    while addons.status(ID) != Runs::Running {
        assert!(t0.elapsed() < Duration::from_secs(60), "the add-on starts");
        addons.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The songs of that player, with a picture beside them.
fn songs(tmp: &Path) -> Vec<Track> {
    let all: Vec<Track> = ["One", "Two", "Three"].iter().enumerate().map(|(i, t)| song(&tmp.join("PC"), i + 1, t, "Desk Album", 3)).collect();
    let png = tmp.join("PC").join("cover.png").to_string_lossy().into_owned();
    let made = Command::new(realhires::probe::tool("ffmpeg")).args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=300x300", "-frames:v", "1", &png]).status();
    assert!(made.unwrap().success());
    all
}

/// A text of the picture shown, also in a part that scrolls.
fn says(p: &Player, what: &str) -> bool {
    fn has(shapes: &[Shape], what: &str) -> bool {
        shapes.iter().any(|s| match s {
            Shape::Text { text, .. } => text.contains(what),
            Shape::Scroll { shapes, .. } => has(shapes, what),
            _ => false,
        })
    }
    p.remote.addon.as_ref().and_then(|f| f.picture.as_ref()).is_some_and(|x| has(&x.shapes, what))
}

fn rect(p: &Player, key: &str) -> egui::Rect {
    p.remote.addon.as_ref().unwrap().hands.rects[key]
}

#[test]
fn a_phone_works_the_add_on_of_a_computer_260() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-addonremote260a-{}", std::process::id()));
    isolate(&tmp);
    let Some(built) = a::test_addons::build(&tmp.join("built")) else { return };
    let pc_songs = songs(&tmp);
    let (mut addons, hub) = far(&tmp, &built["remote"], &pc_songs);
    let media = netshare::Server::start(
        netshare::Config { name: "Office PC".into(), port: 0, ssdp_port: free_udp_port(), announce: false, udn: netshare::udn_for("office-media"), covers: Some(tmp.join("pc-covers")) },
        Library::new(&pc_songs, &[], &Titles::default()),
    )
    .unwrap();
    hub.set_offer(Some(Offer { generation: 1, media_port: media.port, data: Data::of(&PlayerState::default()), history: None, ..Default::default() }));
    let server = serve(&hub, 0, &tmp);
    let port = server.port;
    let link = pair(&hub, &server);
    let location = link.location.clone();
    let ctx = egui::Context::default();
    let (mut p, _) = phone(&ctx, &tmp);
    p.state.remote_links = vec![link];
    let key = addon_key(ID, &location);

    // ---- from the computer's page: its picture, from edge to edge under a bar with Back
    p.go(Page::Network(remote_key(&location)));
    run_until(&ctx, &mut p, "its add-ons", |p| p.phone.home.iter().any(|(k, _)| k == "library:addon:test.remote"));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Add-ons") && shows(&t, "Test Remote") && shows(&t, "Use this phone as its remote"), "{t:?}");
    tap_row(&ctx, &mut p, "library:addon:test.remote");
    run_until(&ctx, &mut p, "its picture", |p| says(p, "Phone in en, closed, stopped silence"));
    assert_eq!(p.page, Page::Network(key.clone()));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "Test Remote") && shows(&t, "Office PC") && shows(&t, "did nothing, moved 0") && shows(&t, "Open"), "{t:?}");
    assert!(p.phone.hit("menu").is_none() || !shows(&t, "Network"), "no other bar over it: {t:?}");
    assert!(hit(&p, "back").left() < 20.0 && at(&t, "Test Remote").bottom() < rect(&p, "words").top());
    assert!((rect(&p, "found").width() - 380.0).abs() < 1.0 && rect(&p, "tell").right() <= W);
    // the first song's cover comes from the computer
    let first = song_hash(&pc_songs[0].path);
    run_until(&ctx, &mut p, "the cover", |p| p.remote.addon.as_mut().unwrap().hands.away.as_mut().unwrap().of(&first, 48.0).is_some());

    // ---- what is done here reaches the add-on there
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, at(&t, "Open").center());
    run_until(&ctx, &mut p, "the button", |p| says(p, "did open"));
    let at_level = rect(&p, "level");
    tap(&ctx, &mut p, pos2(at_level.left() + 0.75 * at_level.width(), at_level.center().y));
    run_until(&ctx, &mut p, "the slider", |p| says(p, "did level 0.7") || says(p, "did level 0.75"));
    let list = rect(&p, "found").center();
    run(&ctx, &mut p, vec![Event::PointerMoved(list)]);
    run(&ctx, &mut p, vec![Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, -60.0), phase: TouchPhase::Move, modifiers: Default::default(), source: egui::MouseWheelSource::Unknown }]);
    run_until(&ctx, &mut p, "the part that scrolls", |p| p.remote.addon.as_ref().unwrap().hands.scroll.iter().any(|(k, y)| k == "found" && *y > 5.0) && !says(p, "moved 0"));
    let words = rect(&p, "words").center();
    tap(&ctx, &mut p, words);
    let salt = p.remote.addon.as_ref().unwrap().hands.salt.clone();
    let field = egui::Id::unique(("addon-stage", &salt, "words"));
    type_into(&ctx, &mut p, field, "tw");
    run_until(&ctx, &mut p, "the song found there", |p| says(p, "Play Two of 1"));
    ctx.memory_mut(|m| m.surrender_focus(field));
    let t = settle(&ctx, &mut p);
    tap(&ctx, &mut p, at(&t, "Tell").center());
    run_until(&ctx, &mut p, "what it says for a moment", |p| p.lcd_note.as_ref().is_some_and(|n| n.0 == "Told on the device"));

    // ---- the computer does not answer: the last picture with a word over it, until it does
    drop(server);
    run_until(&ctx, &mut p, "the word over it", |p| p.remote.addon.as_ref().is_some_and(|f| !f.error.is_empty()));
    let t0 = Instant::now();
    let t = loop {
        let t = run(&ctx, &mut p, vec![]);
        if shows(&t, "Office PC can't be reached") {
            break t;
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "{t:?}");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(shows(&t, "Tell") && at(&t, "Test Remote").top() < 60.0, "the picture stays: {t:?}");
    let server = serve(&hub, port, &tmp);
    run_until(&ctx, &mut p, "the answer", |p| p.remote.addon.as_ref().is_some_and(|f| f.error.is_empty()));
    let t = settle(&ctx, &mut p);
    assert!(!shows(&t, "Office PC can't be reached"), "{t:?}");

    // ---- switched off there, and on again
    addons.set_on(ID, false);
    run_until(&ctx, &mut p, "the add-on to be off", |p| p.remote.addon.as_ref().is_some_and(|f| f.error == NOT_THERE && f.picture.is_none()));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, NOT_THERE), "{t:?}");
    addons.set_on(ID, true);
    running(&mut addons);
    run_until(&ctx, &mut p, "the picture again", |p| says(p, "Phone in en"));

    // ---- Back: the computer's page; from its ⋯ on the Network page too
    settle(&ctx, &mut p);
    tap_hit(&ctx, &mut p, "back");
    settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Network(remote_key(&location)));
    p.go(Page::Network(String::new()));
    settle(&ctx, &mut p);
    tap_row(&ctx, &mut p, &format!("library-more:{location}"));
    let t = settle(&ctx, &mut p);
    assert!(shows(&t, "What It Plays…"), "{t:?}");
    tap(&ctx, &mut p, at(&t, "Test Remote…").center());
    settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Network(key.clone()));

    // ---- and from the Library page while the computer's library is in use; a library that goes or
    // comes by itself leaves the remote alone
    let own = p.library_entries().len();
    p.connect_library(&location);
    run_until(&ctx, &mut p, "the computer's library", |p| p.connlib.is_connected());
    let t = settle(&ctx, &mut p);
    assert!(p.page == Page::Library && shows(&t, "Test Remote on Office PC") && at(&t, "Test Remote on Office PC").right() <= W, "{t:?}");
    tap(&ctx, &mut p, at(&t, "Test Remote on Office PC").center());
    settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Network(key.clone()));
    p.leave_connected(true);
    run_until(&ctx, &mut p, "the phone's library", |p| p.connlib.connected.is_none() && p.lib.tracks.len() == 1);
    assert_eq!(p.page, Page::Network(key.clone()));
    assert_eq!(p.library_entries().len(), own, "only while its library is in use");
    assert!(p.start_connecting(&location));
    run_until(&ctx, &mut p, "the computer's library again", |p| p.connlib.is_connected());
    settle(&ctx, &mut p);
    assert_eq!(p.page, Page::Network(key));

    // ---- the pairing is removed there: the page to pair on
    hub.forget("phone-id");
    run_until(&ctx, &mut p, "the page to pair on", |p| p.page == Page::Network(remote_key(&location)));
    drop(server);
    addons.shutdown(Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn another_computer_works_the_add_on_260() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-addonremote260b-{}", std::process::id()));
    isolate(&tmp);
    let Some(built) = a::test_addons::build(&tmp.join("built")) else { return };
    let (mut addons, hub) = far(&tmp, &built["remote"], &songs(&tmp));
    let server = serve(&hub, 0, &tmp);
    let link = pair(&hub, &server);
    let location = link.location.clone();
    let mut cfg = Settings::default();
    cfg.analyse_moods = false;
    cfg.theme = "Dark".into();
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = computer(&ctx, &tmp, &cfg, firewall(true, true).0);
    p.state.remote_links = vec![link];
    p.go(Page::Network(remote_key(&location)));
    let t = desk_until(&ctx, &mut p, "its add-ons", |p, _| !p.remote.addon_rows.is_empty());
    assert!(shows(&t, "Use this computer as its remote"), "{t:?}");
    click(&ctx, &mut p, "Test Remote");
    let t = desk_until(&ctx, &mut p, "its picture", |p, t| says(p, "Phone in en, closed") && shows(t, "Shut"));
    // (the sidebar and the playback bar stay, the picture has the rest of the window)
    assert!(shows(&t, "All Songs") && shows(&t, "Office PC"), "{t:?}");
    let (words, tell) = (rect(&p, "words"), rect(&p, "tell"));
    assert!(words.left() > 200.0 && tell.right() < 1024.0 && tell.bottom() < 768.0, "{words:?} {tell:?}");
    click(&ctx, &mut p, "Shut");
    desk_until(&ctx, &mut p, "the button", |p, _| says(p, "did shut"));
    let back = hit(&p, "back").center();
    desk(&ctx, &mut p, vec![Event::PointerMoved(back)]);
    for pressed in [true, false] {
        desk(&ctx, &mut p, vec![Event::PointerButton { pos: back, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
    }
    desk(&ctx, &mut p, vec![]);
    assert_eq!(p.page, Page::Network(remote_key(&location)));
    drop(server);
    addons.shutdown(Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_paired_device_opens_the_add_ons_screen_and_plays_a_song_260() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("English");
    let tmp = std::env::temp_dir().join(format!("rhr-addonremote260c-{}", std::process::id()));
    isolate(&tmp);
    let Some(built) = a::test_addons::build(&tmp.join("built")) else { return };
    let files: Vec<Track> = ["One", "Two"].iter().enumerate().map(|(i, t)| song(&tmp.join("Music"), i + 1, t, "Desk Album", 60)).collect();
    let mut cfg = Settings::default();
    cfg.library_folders = vec![tmp.join("Music").to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    cfg.monthly_mix = false;
    cfg.share_name = "Office PC".into();
    cfg.remote_control = true;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = computer(&ctx, &tmp, &cfg, firewall(true, true).0);
    let manifest = a::probe_here(&built["remote"]).unwrap();
    p.addons.list.install(&built["remote"], manifest).unwrap();
    desk_until(&ctx, &mut p, "the start", |p, _| p.lib.tracks.len() == 2 && !p.library_updating() && p.addons.list.status(ID) == Runs::Running && p.remote.server.is_some());
    desk_until(&ctx, &mut p, "its songs", |p, _| p.remote.hub.as_ref().is_some_and(|h| h.songs().len() == 2));
    let base = format!("http://127.0.0.1:{}", p.remote.server.as_ref().unwrap().port);
    let code = p.remote.hub.as_ref().unwrap().new_code();
    let (token, ..) = remote::pair(&base, &code, "My phone", "phone-1").unwrap();
    let ask = |input: Vec<realhires::json::Value>| remote::addon(&base, &token, ID, &Ask { width: 400.0, height: 700.0, language: "en".into(), input, ..Default::default() });
    let texts = || -> Vec<String> {
        let picture = ask(vec![]).unwrap().picture.unwrap();
        picture.shapes.iter().filter_map(|s| if let Shape::Text { text, .. } = s { Some(text.clone()) } else { None }).collect()
    };
    let told = |what: &str| texts().iter().any(|t| t.contains(what));
    assert!(told("My phone in en, closed, stopped silence"));
    let t = add_ons_page(&ctx, &mut p);
    assert!(shows(&t, "Can be worked from a paired phone or computer."), "{t:?}");

    // ---- its screen opens here, also out of a minimised window, and the device hears of it
    ask(vec![input_json("open", true.into())]).unwrap();
    let mut raw = egui::RawInput::default();
    raw.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { minimized: Some(true), ..Default::default() });
    let (t0, mut asked) = (Instant::now(), vec![]);
    while p.addons.stage.is_none() {
        assert!(t0.elapsed() < Duration::from_secs(20), "the screen");
        asked.extend(ctx.run_logic(&raw, |ctx| p.logic(ctx)).viewport_commands.into_iter().flat_map(|(_, commands)| commands));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(asked.contains(&egui::ViewportCommand::Minimized(false)), "{asked:?}");
    desk(&ctx, &mut p, vec![]);
    assert!(told("open, stopped silence") && remote::status(&base, &token).unwrap().addons[0].open);

    // ---- a song chosen there plays here; a jump is known at once
    ask(vec![input_json("words", "tw".into())]).unwrap();
    ask(vec![input_json("pick", true.into())]).unwrap();
    desk_until(&ctx, &mut p, "the song", |p, _| p.is_playing() && p.now.as_ref().is_some_and(|n| n.path == files[1].path));
    desk_until(&ctx, &mut p, "the device to know", |_, _| told("open, playing Two"));
    p.engine.seek(40.0);
    let t0 = Instant::now();
    desk_until(&ctx, &mut p, "the jump", |_, _| (39..=43).any(|s| told(&format!("at {s}"))));
    assert!(t0.elapsed() < Duration::from_millis(900), "{:?}", t0.elapsed());
    p.engine.pause();

    ask(vec![input_json("shut", true.into())]).unwrap();
    desk_until(&ctx, &mut p, "the screen to close", |p, _| p.addons.stage.is_none());
    desk(&ctx, &mut p, vec![]);
    assert!(told("closed, paused Two"));
    let _ = std::fs::remove_dir_all(&tmp);
}
