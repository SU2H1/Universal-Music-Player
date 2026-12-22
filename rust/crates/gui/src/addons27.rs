//! 2.7 item 6 in the egui player (the test; Rust app only), headlessly in a 1024 x 768
//! window like the CI runners' screens: Settings → Add-ons installs an add-on file after a
//! question and a check in a process of its own (one that crashes is refused with the
//! reason), shows it with its switch, what it does, its settings and Remove…; Add-ons ▸ in
//! a song's menu runs its commands (a notice, a copy), the add-on hears what is played and
//! asks the player for the next song; switched off it leaves the menus, and Remove… takes
//! it away; an add-on that processes the sound (second batch) says so and is given to the
//! engine until it is switched off; Browse add-ons… (third batch) lists the add-ons of a list,
//! installs one after the question (refusing a changed file or another add-on), offers an
//! update and removes it; an add-on file put into the add-ons folder is asked about once and
//! listed with Install….  The test add-ons are `tests/addons/test_addon.c` (`addons::test_addons`).

use egui::{pos2, vec2, Event, PointerButton, Pos2, Rect};
use realhires::addonindex as ix;
use realhires::addons::{self as a, Status};
use realhires::i18n;
use realhires::json::Value;
use realhires::settings::Settings;
use realhires::{musiclib, playerstate, tr};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::player::{ConfirmAction, Page, Player};

const W: f32 = 1024.0;
const H: f32 = 768.0;

fn song(dir: &std::path::Path, n: usize, title: &str) -> String {
    let d = dir.join("Morning");
    std::fs::create_dir_all(&d).unwrap();
    let out = d.join(format!("{:02} {title}.flac", n + 1)).to_string_lossy().into_owned();
    let src = format!("sine=frequency={}:sample_rate=8000:duration=6", 300 + 40 * n);
    let meta = [format!("title={title}"), "artist=Lark".into(), "album=Morning".into(), format!("track={}", n + 1)];
    let mut args: Vec<&str> = vec!["-v", "error", "-y", "-f", "lavfi", "-i", &src];
    for m in &meta {
        args.extend(["-metadata", m.as_str()]);
    }
    args.push(&out);
    assert!(Command::new(realhires::probe::tool("ffmpeg")).args(&args).status().unwrap().success());
    realhires::paths::abspath(&out)
}

pub(crate) fn isolate(tmp: &std::path::Path) {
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
    std::env::remove_var(a::ADDONS_ENV);
    std::env::remove_var(ix::INDEX_ENV);
}

/// One frame: the texts drawn and where.
pub(crate) fn run(ctx: &egui::Context, p: &mut Player, events: Vec<Event>) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), events, ..Default::default() };
    let out = ctx.run_ui(raw, |ui| p.ui(ui));
    let mut texts = vec![];
    out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
    out.drop_without_applying_deltas();
    texts
}

pub(crate) fn settle(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    for _ in 0..4 {
        run(ctx, p, vec![]);
    }
    run(ctx, p, vec![])
}

pub(crate) fn press(ctx: &egui::Context, p: &mut Player, at: Pos2, button: PointerButton) {
    run(ctx, p, vec![Event::PointerMoved(at)]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button, pressed: true, modifiers: Default::default() }]);
    run(ctx, p, vec![Event::PointerButton { pos: at, button, pressed: false, modifiers: Default::default() }]);
}

pub(crate) fn click(ctx: &egui::Context, p: &mut Player, at: Pos2) {
    press(ctx, p, at, PointerButton::Primary);
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
}

pub(crate) fn last(texts: &[(String, Rect)], text: &str) -> Pos2 {
    let found = texts.iter().rev().find(|(t, _)| t == text).map(|(_, r)| r.center());
    found.unwrap_or_else(|| panic!("no {text:?} in {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>()))
}

pub(crate) fn has(texts: &[(String, Rect)], text: &str) -> bool {
    texts.iter().any(|(t, _)| t == text)
}

pub(crate) fn button(ctx: &egui::Context, p: &mut Player, text: &str) {
    let t = settle(ctx, p);
    click(ctx, p, last(&t, text));
}

pub(crate) fn run_until(ctx: &egui::Context, p: &mut Player, what: &str, done: impl Fn(&Player) -> bool) {
    let t0 = Instant::now();
    while !done(p) {
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
        run(ctx, p, vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The message box shown (title, text); OK closes it.
pub(crate) fn notice(ctx: &egui::Context, p: &mut Player, what: &str) -> (String, String) {
    run_until(ctx, p, what, |p| matches!(p.confirm, Some(ConfirmAction::Notice { .. })));
    let Some(ConfirmAction::Notice { title, text }) = p.confirm.clone() else { unreachable!() };
    let t = settle(ctx, p);
    assert!(has(&t, &text), "{what}: the message {text:?} is shown");
    button(ctx, p, "OK");
    assert!(p.confirm.is_none());
    (title, text)
}

/// Right-clicks the song `title` on the page and clicks `item` in the Add-ons submenu.
pub(crate) fn addon_command(ctx: &egui::Context, p: &mut Player, title: &str, item: &str) {
    let t = settle(ctx, p);
    let row = t.iter().rev().find(|(s, r)| s == title && r.left() > 200.0).map(|(_, r)| r.center()).expect("the song's row");
    press(ctx, p, row, PointerButton::Secondary);
    let t = settle(ctx, p);
    let at = last(&t, "Add-ons");
    run(ctx, p, vec![Event::PointerMoved(at)]);
    let t = settle(ctx, p);
    let to = last(&t, item);
    run(ctx, p, vec![Event::PointerMoved(pos2(to.x, at.y))]);
    let t = settle(ctx, p);
    press(ctx, p, last(&t, item), PointerButton::Primary);
    run(ctx, p, vec![Event::PointerMoved(pos2(W - 5.0, H - 5.0))]);
    settle(ctx, p);
}

/// The items of the song `title`'s menu (Esc closes it again).
fn menu_of(ctx: &egui::Context, p: &mut Player, title: &str) -> Vec<String> {
    let before = settle(ctx, p);
    let row = before.iter().rev().find(|(s, r)| s == title && r.left() > 200.0).map(|(_, r)| r.center()).expect("the song's row");
    press(ctx, p, row, PointerButton::Secondary);
    let after = settle(ctx, p);
    let n = before.len().min(after.len());
    let first_new = (0..n).find(|&i| before[i].0 != after[i].0).unwrap_or(n);
    let items = after[first_new..].iter().map(|(t, _)| t.clone()).collect();
    run(ctx, p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    settle(ctx, p);
    items
}

pub(crate) fn add_ons_page(ctx: &egui::Context, p: &mut Player) -> Vec<(String, Rect)> {
    p.go(Page::Settings);
    p.settings_group = crate::pages::settings_tab_of(crate::pages::ADDONS_GROUP);
    settle(ctx, p)
}

/// Install from file… with `file`, the question answered with Install, and the message.
fn install(ctx: &egui::Context, p: &mut Player, file: &str) -> String {
    crate::addonwin::tests::CHOSEN.with(|c| c.borrow_mut().push(file.to_string()));
    add_ons_page(ctx, p);
    button(ctx, p, "Install from file…");
    assert_eq!(p.confirm, Some(ConfirmAction::InstallAddon(file.to_string())), "the question comes first");
    let t = settle(ctx, p);
    assert!(has(&t, &a::install_question(&a::file_name(file))), "the question names the file and says what an add-on is");
    button(ctx, p, "Install");
    run_until(ctx, p, "the check", |p| p.addons.checking.is_none());
    notice(ctx, p, "the result of the check").1
}

#[test]
fn addons_27_install_commands_playback_off_and_remove() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    i18n::set_thread_language("en");
    let tmp = std::env::temp_dir().join(format!("rhr-addons27-{}", std::process::id()));
    isolate(&tmp);
    let Some(built) = a::test_addons::build(&tmp.join("built")) else { return };
    let music = tmp.join("Music");
    let dawn = song(&music, 0, "Dawn");
    let noon = song(&music, 1, "Noon");
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 2 && !p.library_updating());
    assert_eq!(p.addons.list.dir, tmp.join("addons"), "the add-ons folder is next to player.json");

    // ---- Settings → Add-ons, empty
    let t = add_ons_page(&ctx, &mut p);
    for text in ["Add-ons", a::NONE_YET, a::NOTE, "Install from file…", "Open add-ons folder"] {
        assert!(has(&t, text), "{text:?} is shown");
    }
    assert!(!has(&t, "Restore the defaults of this group"), "the group has no settings of settings.json");

    // ---- an add-on that crashes is refused with the reason, and nothing is installed
    assert_eq!(install(&ctx, &mut p, &built["crash"]), a::CRASHED);
    assert!(p.addons.list.entries.is_empty());
    // Cancel asks nothing more
    crate::addonwin::tests::CHOSEN.with(|c| c.borrow_mut().push(built["good"].clone()));
    button(&ctx, &mut p, "Install from file…");
    button(&ctx, &mut p, "Cancel");
    assert!(p.confirm.is_none() && p.addons.checking.is_none());

    // ---- the test add-on passes: installed, switched on, started, shown
    assert_eq!(install(&ctx, &mut p, &built["good"]), a::installed("Test Echo"));
    run_until(&ctx, &mut p, "the start", |p| p.addons.list.status("test.echo") == Status::Running);
    let t = settle(&ctx, &mut p);
    for text in [
        "Test Echo 1.2",
        "by The tests",
        "Running",
        "Answers the player's messages, for the tests.",
        "In the songs' menus: Count the songs, Copy with prefix, Tell the status, Play the next song",
        "Prefix",
        "Loud",
        "Level",
        "3",
        "Restore its settings",
        "Web page",
        "Remove…",
    ] {
        assert!(has(&t, text), "{text:?} is shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    }
    let file = tmp.join("addons").join(&p.addons.list.entries[0].file);
    assert!(file.is_file(), "the file is in the add-ons folder");
    button(&ctx, &mut p, "Web page");
    assert_eq!(crate::web::fake::opened(), ["https://example.invalid/echo"]);
    // a setting changed elsewhere is shown; Restore its settings gives the defaults back
    p.addons.list.set_setting("test.echo", "level", Value::Int(7));
    assert!(has(&settle(&ctx, &mut p), "7"));
    button(&ctx, &mut p, "Restore its settings");
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "3") && !has(&t, "7"));
    assert_eq!(p.addons.list.entries[0].settings.get("level"), Some(&Value::Float(3.0)));

    // ---- Add-ons ▸ in a song's menu: a notice, and a copy
    p.go(Page::AllSongs);
    let items = menu_of(&ctx, &mut p, "Dawn");
    assert!(items.iter().any(|i| i == "Add-ons"), "the song's menu has Add-ons: {items:?}");
    addon_command(&ctx, &mut p, "Dawn", "Count the songs");
    assert_eq!(notice(&ctx, &mut p, "the count"), ("Test Echo".to_string(), "1 songs: Dawn".to_string()));
    addon_command(&ctx, &mut p, "Noon", "Copy with prefix");
    run_until(&ctx, &mut p, "the copy", |p| p.addons.copied.is_some());
    assert_eq!(p.addons.copied.as_deref(), Some("> Noon"));

    // ---- playback: the add-on hears the song, and asks for the next one
    p.play_list(vec![dawn.clone(), noon.clone()], Some(&dawn), "Songs");
    run_until(&ctx, &mut p, "Dawn playing", |p| p.is_playing());
    settle(&ctx, &mut p);
    addon_command(&ctx, &mut p, "Dawn", "Tell the status");
    let (_, text) = notice(&ctx, &mut p, "the status");
    assert_eq!(text, "playing Dawn, prefix > , plays 1");
    addon_command(&ctx, &mut p, "Dawn", "Play the next song");
    run_until(&ctx, &mut p, "the next song", |p| p.now.as_ref().is_some_and(|n| n.path == noon));
    p.engine.pause();

    // ---- switched off: it leaves the menus; on again, it starts again
    add_ons_page(&ctx, &mut p);
    button(&ctx, &mut p, "Test Echo 1.2");
    assert_eq!(p.addons.list.status("test.echo"), Status::Off);
    assert!(has(&settle(&ctx, &mut p), "Switched off"));
    p.go(Page::AllSongs);
    let items = menu_of(&ctx, &mut p, "Dawn");
    assert!(!items.iter().any(|i| i == "Add-ons"), "no Add-ons while it is off: {items:?}");
    add_ons_page(&ctx, &mut p);
    button(&ctx, &mut p, "Test Echo 1.2");
    run_until(&ctx, &mut p, "the start again", |p| p.addons.list.status("test.echo") == Status::Running);
    let saved = std::fs::read_to_string(tmp.join("addons").join(a::STATE_FILE)).unwrap();
    assert!(saved.contains("\"on\": true") && saved.contains("test.echo"), "{saved}");

    // ---- Remove…: asked first, then gone with its file
    button(&ctx, &mut p, "Remove…");
    assert_eq!(p.confirm, Some(ConfirmAction::RemoveAddon("test.echo".into(), "Test Echo".into())));
    assert!(has(&settle(&ctx, &mut p), &a::remove_question("Test Echo")));
    button(&ctx, &mut p, "Remove");
    assert!(p.addons.list.entries.is_empty());
    assert!(has(&settle(&ctx, &mut p), a::NONE_YET));
    if !cfg!(windows) {
        assert!(!file.exists(), "its file is deleted");
    }

    // ---- second batch: an add-on that processes the sound says so, and the engine gets it
    assert_eq!(install(&ctx, &mut p, &built["gain"]), a::installed("Test Gain"));
    run_until(&ctx, &mut p, "the gain add-on", |p| p.engine.addon_names() == ["Test Gain"]);
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Test Gain 1.0") && has(&t, "Processes the sound, after the VST plugins."));
    button(&ctx, &mut p, "Test Gain 1.0");
    run_until(&ctx, &mut p, "the gain add-on off", |p| p.engine.addon_names().is_empty());
    p.addons.list.remove("test.gain");
    assert!(has(&settle(&ctx, &mut p), a::NONE_YET));

    // ---- third batch: Browse add-ons…, with a list in a file (the tests never read the real one)
    let list_dir = tmp.join("list");
    std::fs::create_dir_all(&list_dir).unwrap();
    let (gain, echo) = (std::fs::read(&built["gain"]).unwrap(), std::fs::read(&built["good"]).unwrap());
    std::fs::write(list_dir.join("gain.bin"), &gain).unwrap();
    std::fs::write(list_dir.join("echo.bin"), &echo).unwrap();
    let here = ix::platform().expect("a computer the player is made for");
    let file = |name: &str, data: &[u8]| format!(r#"{{"{here}": {{"url": "{name}", "sha256": "{}", "size": {}}}}}"#, ix::sha256_hex(data), data.len());
    let entry = |id: &str, name: &str, version: &str, files: String, api: u32| {
        format!(r#"{{"id": "{id}", "name": "{name}", "version": "{version}", "author": "The tests", "description": "Listed {name}.", "api": {api}, "files": {files}}}"#)
    };
    let write_list = |gain_version: &str| {
        let wrong_hash = format!(r#"{{"{here}": {{"url": "gain.bin", "sha256": "{}", "size": {}}}}}"#, "0".repeat(64), gain.len());
        let entries = [
            entry("test.gain", "Test Gain", gain_version, file("gain.bin", &gain), 1),
            entry("test.liar", "Test Liar", "1.0", file("echo.bin", &echo), 1),
            entry("test.broken", "Test Broken", "1.0", wrong_hash, 1),
            entry("test.elsewhere", "Test Elsewhere", "1.0", "{}".into(), 1),
            entry("test.future", "Test Future", "1.0", file("gain.bin", &gain), 2),
            entry("test.newer", "Test Newer", "1.0", file("gain.bin", &gain), 1).replacen('{', r#"{"player": "999.0.0", "#, 1),
        ];
        let list = format!(r#"{{"format": "{}", "version": 1, "addons": [{}, 7]}}"#, ix::FORMAT, entries.join(", "));
        std::fs::write(list_dir.join("index.json"), list).unwrap();
    };
    write_list("1.0");
    std::env::set_var(ix::INDEX_ENV, list_dir.join("index.json"));
    add_ons_page(&ctx, &mut p);
    button(&ctx, &mut p, "Browse add-ons…");
    assert!(p.addons.browser.open);
    run_until(&ctx, &mut p, "the list", |p| p.addons.browser.index.is_some());
    let t = settle(&ctx, &mut p);
    for text in ["Browse add-ons", ix::ABOUT, "Test Gain 1.0", "Listed Test Gain.", ix::SKIPPED_ONE] {
        assert!(has(&t, text), "{text:?} is shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    }
    // the search box; an add-on without a file for this computer, or for another interface
    p.addons.browser.query = "elsewhere".into();
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Test Elsewhere 1.0") && has(&t, ix::NOT_FOR_HERE) && !has(&t, "Test Gain 1.0") && !has(&t, "Install"));
    p.addons.browser.query = "future".into();
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Test Future 1.0") && has(&t, &a::wrong_api(2)) && !has(&t, "Install"));
    p.addons.browser.query = "newer".into();
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Test Newer 1.0") && has(&t, &ix::needs_player("999.0.0")) && !has(&t, "Install"));
    p.addons.browser.query = "nothing like it".into();
    assert!(has(&settle(&ctx, &mut p), "No add-on matches your search."));
    // Install: the question, then the download, the check and the install
    p.addons.browser.query = "Test Gain".into();
    button(&ctx, &mut p, "Install");
    assert_eq!(p.confirm, Some(ConfirmAction::InstallListed("test.gain".into(), "Test Gain 1.0".into())));
    assert!(has(&settle(&ctx, &mut p), &a::install_question("Test Gain 1.0")), "the add-on question comes first");
    button(&ctx, &mut p, "Install");
    assert_eq!(notice(&ctx, &mut p, "the install from the list"), ("Install add-on".to_string(), a::installed("Test Gain")));
    run_until(&ctx, &mut p, "the start", |p| p.addons.list.status("test.gain") == Status::Running);
    assert!(p.addons.downloaded.is_none() && p.addons.expected.is_none());
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Installed") && has(&t, "Remove…") && !has(&t, "Install"), "installed: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    // a newer version in the list: Update to …, after Refresh
    write_list("1.1");
    button(&ctx, &mut p, "Refresh");
    run_until(&ctx, &mut p, "the list again", |p| p.addons.browser.index.is_some());
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Update to 1.1") && has(&t, "Version 1.0 is installed."));
    // a file that is another add-on, and a file that is not the one listed, are refused
    p.addons.browser.query = "Test Liar".into();
    button(&ctx, &mut p, "Install");
    button(&ctx, &mut p, "Install");
    assert_eq!(notice(&ctx, &mut p, "the liar").1, ix::not_the_listed("Test Liar", "test.echo"));
    p.addons.browser.query = "Test Broken".into();
    button(&ctx, &mut p, "Install");
    button(&ctx, &mut p, "Install");
    assert_eq!(notice(&ctx, &mut p, "the broken file").1, ix::download_failed("Test Broken", ix::WRONG_HASH));
    assert_eq!(p.addons.list.entries.iter().map(|e| e.id()).collect::<Vec<_>>(), ["test.gain"], "nothing else was installed");
    // Remove… from the browser
    p.addons.browser.query = "Test Gain".into();
    button(&ctx, &mut p, "Remove…");
    assert_eq!(p.confirm, Some(ConfirmAction::RemoveAddon("test.gain".into(), "Test Gain".into())));
    button(&ctx, &mut p, "Remove");
    assert!(p.addons.list.entries.is_empty());
    assert!(has(&settle(&ctx, &mut p), "Install"));
    // a list that cannot be read says why; Esc closes the browser
    std::fs::write(list_dir.join("index.json"), "{}").unwrap();
    button(&ctx, &mut p, "Refresh");
    run_until(&ctx, &mut p, "the bad list", |p| p.addons.browser.index.is_some());
    assert!(has(&settle(&ctx, &mut p), ix::NOT_A_LIST));
    run(&ctx, &mut p, vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
    assert!(!p.addons.browser.open);
    std::env::remove_var(ix::INDEX_ENV);
    add_ons_page(&ctx, &mut p);

    // ---- 2.7.0: an add-on file put into the add-ons folder (as themes go into theirs): asked
    // about once at the start, listed with Install… until it is installed
    let name = format!("Dropped Gain{}", a::test_addons::suffix());
    let dropped = p.addons.list.dir.join(&name);
    std::fs::copy(&built["gain"], &dropped).unwrap();
    p.addons_found_scan(true);
    run_until(&ctx, &mut p, "the question about the file", |p| matches!(p.confirm, Some(ConfirmAction::InstallFound(_))));
    assert!(has(&settle(&ctx, &mut p), &a::found_question(&name)));
    button(&ctx, &mut p, "Cancel");
    assert!(p.confirm.is_none() && dropped.exists(), "Cancel leaves the file");
    let t = settle(&ctx, &mut p);
    assert!(has(&t, "Found in the add-ons folder") && has(&t, &name) && has(&t, "Install…"));
    p.addons_found_scan(true);
    settle(&ctx, &mut p);
    assert!(p.confirm.is_none(), "asked once only");
    button(&ctx, &mut p, "Install…");
    assert_eq!(p.confirm, Some(ConfirmAction::InstallFound(dropped.to_string_lossy().into_owned())));
    button(&ctx, &mut p, "Install");
    assert_eq!(notice(&ctx, &mut p, "the install of the file put there").1, a::installed("Test Gain"));
    assert!(!dropped.exists(), "the file put there became the add-ons folder's own copy");
    let t = settle(&ctx, &mut p);
    assert!(!has(&t, "Found in the add-ons folder") && has(&t, "Test Gain 1.0"));
    p.addons.list.remove("test.gain");
    assert!(has(&settle(&ctx, &mut p), a::NONE_YET));

    // ---- in Japanese
    i18n::set_thread_language("ja");
    for text in ["Add-ons", "Install from file…", "Open add-ons folder", "Install add-on", "Remove add-on", "Running", "Switched off", "Web page", "Restore its settings"] {
        assert_ne!(i18n::tr(text), text, "{text:?} has Japanese");
    }
    for text in a::FIXED_MESSAGES {
        assert_ne!(i18n::tr_text(text), text, "{text:?} has Japanese");
    }
    assert_ne!(i18n::tr_text(&a::installed("Test Echo")), a::installed("Test Echo"));
    assert_ne!(i18n::tr_text(&a::install_question("x.so")), a::install_question("x.so"));
    assert_ne!(i18n::tr("Processes the sound, after the VST plugins."), "Processes the sound, after the VST plugins.");
    let on = a::on_text(&["Test Gain".to_string()]);
    assert_eq!(i18n::tr_text(&on), "アドオン（Test Gain）が音を加工するため、サンプルが変わります。");
    for text in ix::FIXED_MESSAGES {
        assert_ne!(i18n::tr_text(text), text, "{text:?} has Japanese");
    }
    assert_eq!(
        i18n::tr_text(&ix::download_failed("Test Broken", ix::WRONG_HASH)),
        "Test Brokenをダウンロードできませんでした：届いたファイルが一覧に載っているものと違います（SHA-256が一致しません）。"
    );
    assert_eq!(i18n::tr_text(&ix::needs_player("2.41.0")), "プレーヤーのバージョン2.41.0以降が必要です。");
    assert_ne!(i18n::tr_text(&ix::list_failed(&ix::http_status(404))), ix::list_failed(&ix::http_status(404)));
    let t = add_ons_page(&ctx, &mut p);
    assert!(has(&t, i18n::tr("Add-ons")) && has(&t, &i18n::tr_text(a::NONE_YET)));
    i18n::set_thread_language("en");
    p.on_exit();
}
