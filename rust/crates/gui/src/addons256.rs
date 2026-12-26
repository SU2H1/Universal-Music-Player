//! 2.56: what add-ons can reach of the player (the test; `addoncalls.rs`, `addonpage.rs`),
//! headlessly in a 1024 x 768 window with the test add-on "Test Relay", which passes the
//! requests of the test on to the player and tells what it was sent: the library, Up Next and
//! playlists; a change of tags, of lyrics and the deletion of songs, each only after the player's
//! own question; its page, its panel, its commands in the menus of albums and of the player, its
//! keys, its settings and its stage.

use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton};
use realhires::addons::{self as a, Status, Want};
use realhires::json::{self, Value};
use realhires::settings::Settings;
use realhires::{i18n, trash};

use crate::addons27::{add_ons_page, button, click, has, isolate, last, press, run, run_until, settle};
use crate::decks242::song;
use crate::player::{Page, Player};

pub const RELAY: &str = "test.relay";

fn parse(text: &str) -> Value {
    json::parse(text).unwrap_or_else(|e| panic!("{text}: {e:?}"))
}

/// The value at `at` ("items.0.title").
fn at<'v>(v: &'v Value, at: &str) -> &'v Value {
    at.split('.').fold(v, |v, key| {
        let found = match key.parse::<usize>() {
            Ok(i) => v.as_array().and_then(|a| a.get(i)),
            Err(_) => v.get(key),
        };
        found.unwrap_or_else(|| panic!("no {at} in {v:?}"))
    })
}

fn text<'v>(v: &'v Value, key: &str) -> &'v str {
    at(v, key).as_str().unwrap_or_else(|| panic!("{key} of {v:?}"))
}

pub fn quoted(text: &str) -> String {
    json::dumps(&Value::Str(text.to_string()), json::Style::COMPACT)
}

/// Sends the add-on `message` and gives what is under `key` in its answer.
fn answered(ctx: &egui::Context, p: &mut Player, message: &str, key: &str) -> Value {
    let n = p.addons.reach.answers.len();
    assert!(p.addons.list.send(RELAY, &parse(message), Want::Everything));
    let of = |p: &Player| p.addons.reach.answers[n..].iter().find_map(|(_, v)| v.get(key).cloned());
    run_until(ctx, p, message, |p| of(p).is_some());
    of(p).unwrap()
}

/// The add-on makes the request `call` of the player: its answer.
fn ask(ctx: &egui::Context, p: &mut Player, call: &str) -> Value {
    answered(ctx, p, &format!(r#"{{"type": "relay", "relay": {call}}}"#), "said")
}

fn done(ctx: &egui::Context, p: &mut Player, call: &str) {
    let v = ask(ctx, p, call);
    assert_eq!(v.get("ok").and_then(Value::as_bool), Some(true), "{call}: {v:?}");
}

fn refused(ctx: &egui::Context, p: &mut Player, call: &str, why: &str) {
    let v = ask(ctx, p, call);
    assert!(v.get("error").and_then(Value::as_str).is_some_and(|e| e.contains(why)), "{call}: {v:?}");
}

/// The add-on answers with this.
pub fn says(ctx: &egui::Context, p: &mut Player, answer: &str) {
    p.addons.list.send(RELAY, &parse(&format!(r#"{{"type": "say", "say": {answer}}}"#)), Want::Everything);
    let n = p.addons.reach.answers.len();
    run_until(ctx, p, answer, |p| p.addons.reach.answers.len() > n);
    settle(ctx, p);
}

/// Waits until the add-on has been sent a message `of` picks, and gives it.  The add-on tells
/// each message once, so the others that came with it are gone: `told_each()` waits for several.
fn told(ctx: &egui::Context, p: &mut Player, what: &str, of: impl Fn(&Value) -> bool) -> Value {
    let [m] = told_each(ctx, p, what, [&of]);
    m
}

/// ... a message for each of `of`, which may come together and in any order.
fn told_each<const N: usize>(ctx: &egui::Context, p: &mut Player, what: &str, of: [&dyn Fn(&Value) -> bool; N]) -> [Value; N] {
    let t0 = std::time::Instant::now();
    let mut found = [const { None }; N];
    loop {
        let heard = answered(ctx, p, r#"{"type": "heard"}"#, "heard");
        for (m, of) in found.iter_mut().zip(of).filter(|(m, _)| m.is_none()) {
            *m = heard.as_array().unwrap().iter().find(|m| of(m)).cloned();
        }
        if found.iter().all(Option::is_some) {
            return found.map(Option::unwrap);
        }
        assert!(t0.elapsed().as_secs() < 60, "the add-on was not told {what}: {heard:?}, {found:?}");
        settle(ctx, p);
    }
}

fn input(ctx: &egui::Context, p: &mut Player, key: &str) -> Value {
    told(ctx, p, key, |m| m.get("type").and_then(Value::as_str) == Some("input") && m.get("key").and_then(Value::as_str) == Some(key))
}

fn change_of(topic: &str) -> impl Fn(&Value) -> bool + '_ {
    move |m| m.get("what").and_then(Value::as_array).is_some_and(|w| w.iter().any(|t| t.as_str() == Some(topic)))
}

fn changed(ctx: &egui::Context, p: &mut Player, topic: &str) {
    told(ctx, p, topic, change_of(topic));
}

fn key(ctx: &egui::Context, p: &mut Player, key: Key, modifiers: Modifiers) {
    for pressed in [true, false] {
        run(ctx, p, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
    }
}

pub fn player(tmp: &std::path::Path) -> Option<(egui::Context, Player, Vec<String>)> {
    i18n::set_thread_language("en");
    isolate(tmp);
    let built = a::test_addons::build(&tmp.join("built"))?;
    let music = tmp.join("Music");
    let songs = vec![song(&music, "Morning", 1, "Dawn"), song(&music, "Morning", 2, "Noon"), song(&music, "Evening", 1, "Dusk")];
    let mut cfg = Settings::default();
    cfg.library_folders = vec![music.to_string_lossy().into_owned()];
    cfg.analyse_moods = false;
    realhires::settings::save(&cfg, None).unwrap();
    let ctx = egui::Context::default();
    let mut p = Player::new(&ctx, cfg, vec![]);
    run_until(&ctx, &mut p, "the library", |p| p.lib.tracks.len() == 3 && !p.library_updating());
    let manifest = a::probe_here(&built["relay"]).unwrap();
    p.addons.list.install(&built["relay"], manifest).unwrap();
    run_until(&ctx, &mut p, "the start", |p| p.addons.list.status(RELAY) == Status::Running);
    settle(&ctx, &mut p);
    Some((ctx, p, songs))
}

#[test]
fn an_add_on_reaches_the_whole_player_and_the_users_files_only_after_a_question_256() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-addons256-{}", std::process::id()));
    let Some((ctx, mut p, songs)) = player(&tmp) else { return };
    let (ctx, p) = (&ctx, &mut p);
    let [dawn, noon, dusk] = [0, 1, 2].map(|i| quoted(&songs[i]));

    // ---- the library: a part of the songs, words, an album's songs, the albums and artists
    let v = ask(ctx, p, r#"{"call": "library", "of": "songs", "sort": "title", "count": 2}"#);
    assert_eq!((at(&v, "total").as_i64(), text(&v, "items.0.title"), text(&v, "items.1.title")), (Some(3), "Dawn", "Dusk"), "{v:?}");
    let v = ask(ctx, p, r#"{"call": "library", "of": "songs", "query": "noo"}"#);
    assert_eq!((at(&v, "total").as_i64(), text(&v, "items.0.path")), (Some(1), songs[1].as_str()));
    let v = ask(ctx, p, r#"{"call": "library", "of": "albums"}"#);
    assert_eq!(at(&v, "total").as_i64(), Some(2));
    let morning = at(&v, "items").as_array().unwrap().iter().find(|a| text(a, "title") == "Morning").unwrap().clone();
    assert_eq!(at(&morning, "songs").as_i64(), Some(2));
    let album = quoted(text(&morning, "id"));
    let v = ask(ctx, p, &format!(r#"{{"call": "library", "of": "songs", "in": {{"of": "albums", "id": {album}}}}}"#));
    assert_eq!(at(&v, "total").as_i64(), Some(2), "{v:?}");
    let v = ask(ctx, p, r#"{"call": "library", "of": "artists"}"#);
    assert_eq!(text(&v, "items.0.name"), "Lark");
    refused(ctx, p, r#"{"call": "library", "of": "planets"}"#, "of");

    // ---- playing: a list from one of its songs, Up Next, the settings of the playback bar
    done(ctx, p, &format!(r#"{{"call": "play_songs", "songs": [{dawn}, {noon}, {dusk}], "start": {noon}, "name": "My mix"}}"#));
    run_until(ctx, p, "Noon", |p| p.is_playing() && p.now.as_ref().is_some_and(|n| n.path == songs[1]));
    changed(ctx, p, "queue");
    let v = ask(ctx, p, r#"{"call": "queue"}"#);
    assert_eq!((text(&v, "name"), text(&v, "song.title"), text(&v, "up_next.0.title")), ("My mix", "Noon", "Dusk"));
    done(ctx, p, &format!(r#"{{"call": "queue_songs", "songs": [{dawn}], "next": true}}"#));
    let v = ask(ctx, p, r#"{"call": "queue"}"#);
    assert_eq!((text(&v, "up_next.0.title"), text(&v, "up_next.1.title")), ("Dawn", "Dusk"));
    done(ctx, p, r#"{"call": "change_queue", "do": "move", "at": 1, "to": 0}"#);
    assert_eq!(text(&ask(ctx, p, r#"{"call": "queue"}"#), "up_next.0.title"), "Dusk");
    done(ctx, p, r#"{"call": "change_queue", "do": "remove", "at": 1}"#);
    assert_eq!(at(&ask(ctx, p, r#"{"call": "queue"}"#), "total").as_i64(), Some(1));
    refused(ctx, p, r#"{"call": "change_queue", "do": "jump", "at": 5}"#, "at");
    done(ctx, p, r#"{"call": "change_queue", "do": "jump", "at": 0}"#);
    run_until(ctx, p, "Dusk", |p| p.now.as_ref().is_some_and(|n| n.path == songs[2]));
    p.engine.pause();
    refused(ctx, p, r#"{"call": "play_songs", "songs": ["/nowhere.flac"]}"#, "library");
    let v = ask(ctx, p, r#"{"call": "set_player", "volume": 0.25, "repeat": "song", "sleep": 10, "equalizer": {"preset": "Rock"}}"#);
    assert_eq!((at(&v, "volume").as_f64(), text(&v, "repeat"), at(&v, "equalizer.on").as_bool()), (Some(0.25), "song", Some(true)), "{v:?}");
    assert!(p.state.volume == 0.25 && p.sleep.is_some() && p.state.eq.preset == "Rock");
    changed(ctx, p, "player");
    refused(ctx, p, r#"{"call": "set_player", "volume": 1, "repeat": "twice"}"#, "repeat");
    assert_eq!(p.state.volume, 0.25, "nothing of it was done");
    done(ctx, p, r#"{"call": "go_to", "page": "songs"}"#);
    assert_eq!(p.page, Page::AllSongs);
    done(ctx, p, &format!(r#"{{"call": "go_to", "of": "albums", "id": {album}}}"#));
    assert!(matches!(p.page, Page::Album(_)));

    // ---- likes, and playlists: it changes only those it made
    done(ctx, p, &format!(r#"{{"call": "rate", "songs": [{noon}], "as": "like"}}"#));
    assert!(p.state.is_liked(&songs[1]));
    changed(ctx, p, "likes");
    let own = p.new_playlist("The user's", &[songs[0].clone()]);
    let v = ask(ctx, p, &format!(r#"{{"call": "playlist", "do": "create", "name": "Made", "songs": [{dawn}]}}"#));
    let made = text(&v, "id").to_string();
    done(ctx, p, &format!(r#"{{"call": "playlist", "do": "set", "id": "{made}", "songs": [{dusk}, {noon}]}}"#));
    assert_eq!(p.playlist_songs(&made), vec![songs[2].clone(), songs[1].clone()]);
    done(ctx, p, &format!(r#"{{"call": "playlist", "do": "add", "id": "{own}", "songs": [{noon}]}}"#));
    for what in ["remove", "set", "rename", "delete"] {
        refused(ctx, p, &format!(r#"{{"call": "playlist", "do": "{what}", "id": "{own}", "name": "Mine"}}"#), "did not make");
    }
    assert_eq!(p.playlist_songs(&own).len(), 2);
    done(ctx, p, &format!(r#"{{"call": "playlist", "do": "delete", "id": "{made}"}}"#));
    assert!(p.state.playlist(&made).is_none() && p.state.playlist(&own).is_some());

    // ---- a question of its own
    done(ctx, p, r#"{"call": "ask", "key": "sure", "text": "Shall I?", "yes": "Do it"}"#);
    run_until(ctx, p, "the question", |p| p.confirm.is_some());
    let t = settle(ctx, p);
    assert!(has(&t, "Test Relay") && has(&t, "Shall I?"), "{t:?}");
    button(ctx, p, "Do it");
    assert_eq!(at(&input(ctx, p, "sure"), "value").as_bool(), Some(true));
    done(ctx, p, r#"{"call": "ask", "key": "other", "text": "And this?", "no": "Rather not"}"#);
    run_until(ctx, p, "the question", |p| p.confirm.is_some());
    button(ctx, p, "Rather not");
    assert_eq!(at(&input(ctx, p, "other"), "value").as_bool(), Some(false));

    // ---- tags: nothing is written before the user has said yes, nor after a no
    let title = |p: &Player| p.lib.track(&songs[0]).unwrap().title.clone();
    let call = format!(r#"{{"call": "change_tags", "changes": [{{"path": {dawn}, "tags": {{"title": "Daybreak"}}}}]}}"#);
    refused(ctx, p, r#"{"call": "change_tags", "changes": [{"path": "/etc/passwd", "tags": {"title": "x"}}]}"#, "not a song");
    let finished = |m: &Value| m.get("type").and_then(Value::as_str) == Some("done");
    let before = std::fs::read(&songs[0]).unwrap();
    done(ctx, p, &call);
    run_until(ctx, p, "the question", |p| p.confirm.is_some());
    let t = settle(ctx, p);
    assert!(t.iter().any(|(s, _)| s.contains("Test Relay wants to change the tags of 1 song") && s.contains("Daybreak")), "{t:?}");
    button(ctx, p, "Cancel");
    let m = told(ctx, p, "the no", finished);
    assert_eq!((text(&m, "call"), at(&m, "saved").as_i64()), ("change_tags", Some(0)));
    assert!(std::fs::read(&songs[0]).unwrap() == before && title(p) == "Dawn");
    done(ctx, p, &call);
    run_until(ctx, p, "the question again", |p| p.confirm.is_some());
    button(ctx, p, "Change");
    // (the library changes while the tags are written: the add-on can hear of it first)
    let [m, _] = told_each(ctx, p, "the yes and the library's change", [&finished, &change_of("library")]);
    assert_eq!((at(&m, "saved").as_i64(), at(&m, "failed").as_i64()), (Some(1), Some(0)));
    run_until(ctx, p, "the new title", |p| title(p) == "Daybreak");

    // ---- lyrics, and songs put into the bin
    done(ctx, p, &format!(r#"{{"call": "save_lyrics", "path": {noon}, "text": "[00:01.00] High up\n[00:02.00] It stands"}}"#));
    run_until(ctx, p, "the question", |p| p.confirm.is_some());
    let lrc = std::path::Path::new(&songs[1]).with_extension("lrc");
    assert!(!lrc.exists());
    button(ctx, p, "Save");
    assert_eq!(at(&told(ctx, p, "the lyrics", finished), "saved").as_i64(), Some(1));
    assert!(std::fs::read_to_string(&lrc).unwrap().contains("High up"));
    done(ctx, p, &format!(r#"{{"call": "delete_songs", "songs": [{dusk}]}}"#));
    run_until(ctx, p, "the question", |p| p.confirm.is_some());
    let t = settle(ctx, p);
    assert!(t.iter().any(|(s, _)| s.contains("Test Relay asks for this.")), "{t:?}");
    assert!(std::path::Path::new(&songs[2]).exists());
    let yes = t.iter().rev().map(|(s, _)| s.clone()).find(|s| s.starts_with("Move to") || s.starts_with("Delete")).expect("the button");
    button(ctx, p, &yes);
    run_until(ctx, p, "Dusk gone", |p| !p.lib.has(&songs[2]));
    assert!(!std::path::Path::new(&songs[2]).exists());
    let bin = std::path::PathBuf::from(std::env::var_os(trash::TRASH_ENV).unwrap());
    fn files(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { files(&e.path()) } else { 1 }).sum()
    }
    assert!(files(&bin) >= 1, "it is in the bin");

    // ---- an add-on that was switched off asks nothing more: its next question never comes
    done(ctx, p, r#"{"call": "ask", "key": "first", "text": "Still there?"}"#);
    done(ctx, p, r#"{"call": "ask", "key": "late", "text": "Too late?"}"#);
    run_until(ctx, p, "the question", |p| p.confirm.is_some());
    p.addons.list.set_on(RELAY, false);
    button(ctx, p, "Cancel");
    settle(ctx, p);
    assert!(p.confirm.is_none());
    p.engine.stop();
}

#[test]
fn an_add_on_has_a_page_a_panel_menus_keys_and_pictures_256() {
    let _env = crate::TEST_ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = std::env::temp_dir().join(format!("rhr-addonpage256-{}", std::process::id()));
    let Some((ctx, mut p, songs)) = player(&tmp) else { return };
    let (ctx, p) = (&ctx, &mut p);
    let of_type = |kind: &'static str| move |m: &Value| m.get("type").and_then(Value::as_str) == Some(kind);
    let shape = |p: &Player, key: &str| p.addons.page.as_ref().unwrap().bench.hands.rects[key];
    let on_page = |p: &Player, key: &str| p.addons.page.as_ref().unwrap().bench.rects[key];

    // ---- its page, from the sidebar: it is told its room and fills it
    assert!(p.sidebar_available().contains(&format!("addon:{RELAY}")));
    p.go(Page::AllSongs);
    button(ctx, p, "Test Relay");
    assert_eq!(p.page, Page::Addon(RELAY.into()));
    let m = told(ctx, p, "the page", of_type("page"));
    assert!(text(&m, "event") == "open" && at(&m, "width").as_f64().unwrap() > 500.0, "{m:?}");
    assert_eq!(answered(ctx, p, r#"{"type": "paint"}"#, "said").get("ok").and_then(Value::as_bool), Some(true));
    let page = format!(
        r##"{{"page": {{"title": "All of it", "keys": ["ArrowUp"], "controls": [
        {{"kind": "row", "shares": [1, 2], "controls": [{{"kind": "toggle", "key": "on", "label": "On", "value": false}},
          {{"kind": "field", "key": "name", "label": "Name", "value": "", "hint": "Type here"}}]}},
        {{"kind": "picture", "key": "pic", "height": 120, "shapes": [
          {{"kind": "fade", "x": 0, "y": 0, "w": 300, "h": 120, "from": "#000000", "to": "#ffffff"}},
          {{"kind": "image", "x": 0, "y": 0, "w": 100, "h": 100, "pixels": "dot"}},
          {{"kind": "words", "x": 110, "y": 4, "w": 80, "size": 14, "fill": "#ff0000", "text": "Words over a few lines"}},
          {{"kind": "icon", "x": 150, "y": 100, "size": 20, "fill": "#ffffff", "name": "play"}},
          {{"kind": "area", "x": 200, "y": 0, "w": 100, "h": 100, "key": "pad"}}]}},
        {{"kind": "list", "key": "found", "menu": [{{"key": "drop", "title": "Drop it"}}], "rows": [
          {{"key": "a", "title": "Row A", "line": "below", "end": "1", "song": {0}}}, {{"key": "b", "title": "Row B", "selected": true}}]}},
        {{"kind": "progress", "label": "Halfway", "value": 0.5}}, {{"kind": "line"}}, {{"kind": "space", "height": 10}},
        {{"kind": "colour", "key": "tint", "label": "Tint", "value": "#ff0000"}}]}}}}"##,
        quoted(&songs[0])
    );
    says(ctx, p, &page);
    let t = settle(ctx, p);
    for text in ["All of it", "On", "Name", "Type here", "Row A", "below", "Row B", "Halfway", "Tint"] {
        assert!(has(&t, text), "{text:?} is shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    }
    assert!(t.iter().any(|(s, _)| s.starts_with("Words over")));
    let toggle = on_page(p, "on");
    click(ctx, p, pos2(toggle.left() + 8.0, toggle.center().y));
    let m = input(ctx, p, "on");
    assert_eq!((at(&m, "value").as_bool(), text(&m, "in")), (Some(true), "page"));
    let field = on_page(p, "name");
    click(ctx, p, field.center());
    run(ctx, p, vec![Event::Text("Ada".into())]);
    assert_eq!(text(&input(ctx, p, "name"), "value"), "Ada");
    key(ctx, p, Key::Enter, Modifiers::NONE);
    assert_eq!(at(&input(ctx, p, "name"), "entered").as_bool(), Some(true));
    let row = on_page(p, "found/a");
    click(ctx, p, row.center());
    let m = input(ctx, p, "found");
    assert_eq!((text(&m, "value.row"), text(&m, "value.do")), ("a", "click"));
    press(ctx, p, row.center(), PointerButton::Secondary);
    button(ctx, p, "Drop it");
    let m = told(ctx, p, "the row's menu", |m| m.get("value").and_then(|v| v.get("do")).and_then(Value::as_str) == Some("drop"));
    assert_eq!(text(&m, "value.row"), "a");
    let pad = shape(p, "pad");
    press(ctx, p, pad.min + vec2(30.0, 40.0), PointerButton::Primary);
    let m = told(ctx, p, "the pointer", |m| m.get("value").and_then(|v| v.get("do")).and_then(Value::as_str) == Some("down"));
    assert_eq!((at(&m, "value.x").as_f64(), at(&m, "value.y").as_f64()), (Some(30.0), Some(40.0)), "{m:?}");
    key(ctx, p, Key::ArrowUp, Modifiers::NONE);
    let m = told(ctx, p, "the key", of_type("key"));
    assert_eq!((text(&m, "key"), text(&m, "in"), at(&m, "down").as_bool()), ("ArrowUp", "page", Some(true)));

    // ---- its panel beside the page, closed by the user; and what runs in the background
    says(ctx, p, r#"{"side": {"title": "Beside", "width": 300, "controls": [{"kind": "buttons", "buttons": [{"key": "go", "title": "Go there"}]}]}}"#);
    let t = settle(ctx, p);
    assert!(has(&t, "Beside") && has(&t, "All of it"));
    button(ctx, p, "Go there");
    assert_eq!(text(&input(ctx, p, "go"), "in"), "side");
    let close = p.addons.side.as_ref().unwrap().bench.rects["close"];
    assert!(close.right() <= 1024.0);
    click(ctx, p, close.center());
    assert!(p.addons.side.is_none());
    told(ctx, p, "the panel's end", |m| of_type("side")(m) && text(m, "event") == "closed");
    says(ctx, p, r#"{"progress": {"text": "Fetching", "value": 0.3, "stop": "enough"}}"#);
    assert!(p.addon_jobs().len() == 1 && p.addon_jobs()[0].stop);
    p.stop_addon_job(0);
    input(ctx, p, "enough");
    says(ctx, p, r#"{"progress": false}"#);
    assert!(p.addon_jobs().is_empty());

    // ---- left, the page is told; an answer to what the user did opens it, another one does not
    p.go(Page::AllSongs);
    told(ctx, p, "the page's end", |m| of_type("page")(m) && text(m, "event") == "closed");
    p.addons.list.send(RELAY, &parse(r#"{"type": "say", "say": {"page": true}}"#), Want::Update);
    settle(ctx, p);
    answered(ctx, p, r#"{"type": "heard"}"#, "heard");
    assert_eq!(p.page, Page::AllSongs);
    says(ctx, p, r#"{"page": true}"#);
    assert_eq!(p.page, Page::Addon(RELAY.into()));

    // ---- a command in an album's menu, one with a key, one in the playback bar's More
    p.go(Page::Albums);
    let t = settle(ctx, p);
    press(ctx, p, last(&t, "Morning"), PointerButton::Secondary);
    let t = settle(ctx, p);
    let to = last(&t, "Add-ons");
    run(ctx, p, vec![Event::PointerMoved(to)]);
    let t = settle(ctx, p);
    let item = last(&t, "Look at it");
    run(ctx, p, vec![Event::PointerMoved(pos2(item.x, to.y))]);
    settle(ctx, p);
    press(ctx, p, item, PointerButton::Primary);
    let m = told(ctx, p, "the command", of_type("command"));
    assert_eq!((text(&m, "id"), text(&m, "of.of"), text(&m, "of.name"), at(&m, "songs").as_array().unwrap().len()), ("look", "albums", "Morning", 2));
    p.play_list(vec![songs[0].clone()], None, "Songs");
    run_until(ctx, p, "Dawn", |p| p.is_playing());
    p.engine.pause();
    key(ctx, p, Key::K, Modifiers::COMMAND | Modifiers::ALT);
    let m = told(ctx, p, "the command's key", of_type("command"));
    assert_eq!((text(&m, "id"), text(&m, "songs.0.title")), ("keyed", "Dawn"));

    // ---- its settings: a note, a button, a colour, a password, a file and a folder
    add_ons_page(ctx, p);
    let t = settle(ctx, p);
    for text in ["A note of the add-on.", "Try it", "Tint", "Password", "Music", "Where", "Open its page", "Show its panel"] {
        assert!(has(&t, text), "{text:?} is shown: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
    }
    button(ctx, p, "Try it");
    assert_eq!(text(&input(ctx, p, "try"), "in"), "settings");

    // ---- its stage with the new shapes and a key, which is not the player's then
    says(ctx, p, r#"{"stage": true}"#);
    says(
        ctx,
        p,
        r##"{"stage": {"bar": false, "every": 20, "keys": ["Space"], "shapes": [
        {"kind": "image", "x": 10, "y": 10, "w": 100, "h": 100, "pixels": "dot", "turn": 30},
        {"kind": "words", "x": 200, "y": 10, "w": 300, "size": 20, "fill": "#ffffff", "text": "On the stage"}]}}"##,
    );
    assert!(has(&settle(ctx, p), "On the stage"));
    key(ctx, p, Key::Space, Modifiers::NONE);
    let m = told(ctx, p, "the stage's key", of_type("key"));
    assert_eq!((text(&m, "key"), text(&m, "in")), ("Space", "stage"));
    assert!(!p.is_playing());
    p.close_addon_stage();

    // ---- in every layout: its entry, its page and its panel
    for style in ["mainstream", "ethical", "skinhead"] {
        p.set_style(style);
        p.go(Page::Library);
        let t = settle(ctx, p);
        assert!(has(&t, "Test Relay"), "{style}: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
        p.go(Page::Addon(RELAY.into()));
        says(ctx, p, &page);
        says(ctx, p, r#"{"side": {"title": "Beside it", "controls": [{"kind": "text", "text": "Up next"}]}}"#);
        let t = settle(ctx, p);
        assert!(has(&t, "All of it") && has(&t, "Beside it"), "{style}: {:?}", t.iter().map(|x| &x.0).collect::<Vec<_>>());
        p.close_addon_side();
    }
    p.addons.list.set_on(RELAY, false);
    settle(ctx, p);
    assert!(p.addons.stage.is_none() && p.addons.page.is_none());
    p.engine.stop();
}
