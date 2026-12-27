//! Add-ons (2.7, issue #13 item 6; Rust app only): the description an add-on gives, the
//! check of a file in a process of its own, and the list of installed add-ons with the test
//! add-ons of `tests/addons/test_addon.c` (installing, starting, commands with their
//! answers, settings, playback messages, requests, switching off and on, removing, the
//! start guard and the folder's clean-up), and (second batch) the add-ons that process the
//! sound: their chain, their settings heard at once, and the end of `process` when one stops.

use std::process::Command;
use std::time::{Duration, Instant};

use realhires::addons::{self as a, Addons, Happening, Manifest, Status};
use realhires::json::{self, Obj, Value};

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("rhr-addons-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn built(name: &str) -> Option<std::collections::HashMap<String, String>> {
    a::test_addons::build(&tmp(&format!("build-{name}")))
}

/// The child of `probe()` in these tests: this test binary, running only `probe_child`.
fn child_command(addon: &str, answer: &str) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "probe_child", "--nocapture", "--test-threads=1", "-q"]);
    c.env("REALHIRES_ADDON_PROBE_CHILD", format!("{addon}\n{answer}"));
    c
}

#[test]
fn probe_child() {
    // (does nothing unless a test started this binary as a check's process)
    if let Ok(args) = std::env::var("REALHIRES_ADDON_PROBE_CHILD") {
        let args: Vec<String> = args.split('\n').map(str::to_string).collect();
        a::probe_main(&args);
    }
}

#[test]
fn the_description_is_checked() {
    let m = Manifest::parse(
        r#"{"id": "maker.tool", "name": "  Tool\u0007 ", "version": "2.0", "commands": [{"id": "go", "title": "Go"}],
            "settings": [{"key": "n", "label": "N", "kind": "number", "default": 50, "min": 1, "max": 9},
                         {"key": "c", "label": "C", "kind": "choice", "choices": ["x", "y"], "default": "z"},
                         {"key": "t", "label": "T", "kind": "toggle", "default": true}],
            "dsp": true, "scene": true, "icon": "flame", "phone": true}"#,
    )
    .unwrap();
    // 2.52: the icon stays in the app's own list of add-ons
    assert_eq!(m.icon, "flame");
    assert_eq!(Manifest::from_json(&m.to_json()).unwrap(), m);
    assert_eq!((m.id.as_str(), m.name.as_str(), m.title()), ("maker.tool", "Tool", "Tool 2.0".to_string()));
    assert_eq!(m.commands.len(), 1);
    assert!(m.dsp && m.scene && m.phone);
    assert!(!Manifest::parse(r#"{"id": "ok", "name": "x", "stage": true}"#).unwrap().phone, "a phone offers only what is made for one");
    // defaults out of range or not a choice are corrected
    assert_eq!(m.settings[0].default, Value::Float(9.0));
    assert_eq!(m.settings[1].default, Value::Str("x".into()));
    assert_eq!(m.settings[2].default, Value::Bool(true));
    // saved values are checked against their setting
    let saved = json::parse(r#"{"n": -4, "c": "y", "t": "yes", "gone": 1}"#).unwrap();
    let clean = m.clean_settings(Some(&saved));
    assert_eq!(json::dumps(&clean, json::Style::COMPACT), r#"{"n":1.0,"c":"y","t":true}"#);
    // the round trip through addons.json
    assert_eq!(Manifest::from_json(&m.to_json()).unwrap(), m);

    for (text, why) in [
        ("not json", a::NOT_JSON),
        ("[1]", a::NOT_JSON),
        (r#"{"name": "x"}"#, a::BAD_ID),
        (r#"{"id": "Upper", "name": "x"}"#, a::BAD_ID),
        (r#"{"id": "a/b", "name": "x"}"#, a::BAD_ID),
        (r#"{"id": "ok"}"#, a::NO_NAME),
        (r#"{"id": "ok", "name": "x", "commands": [{"id": "a", "title": "A"}, {"id": "a", "title": "B"}]}"#, a::BAD_COMMANDS),
        (r#"{"id": "ok", "name": "x", "commands": {"id": "a"}}"#, a::BAD_COMMANDS),
        (r#"{"id": "ok", "name": "x", "settings": [{"key": "k", "label": "K", "kind": ""}]}"#, a::BAD_SETTINGS),
        (r#"{"id": "ok", "name": "x", "settings": [{"key": "k", "label": "K", "kind": "choice"}]}"#, a::BAD_SETTINGS),
    ] {
        assert_eq!(Manifest::parse(text).unwrap_err(), why, "{text}");
    }
    let many: Vec<String> = (0..17).map(|i| format!(r#"{{"id": "c{i}", "title": "C"}}"#)).collect();
    let text = format!(r#"{{"id": "ok", "name": "x", "commands": [{}]}}"#, many.join(","));
    assert_eq!(Manifest::parse(&text).unwrap_err(), a::BAD_COMMANDS);
}

#[test]
fn files_that_cannot_be_add_ons_are_refused_by_name_and_bytes() {
    let dir = tmp("files");
    let gone = dir.join(format!("gone{}", a::test_addons::suffix()));
    assert_eq!(a::check_file(&gone.to_string_lossy()), a::not_found(&format!("gone{}", a::test_addons::suffix())));
    let text = dir.join("readme.txt");
    std::fs::write(&text, "hello").unwrap();
    let wrong = match realhires::vsthost::app_system() {
        "windows" => a::WRONG_FILE_WINDOWS,
        "macos" => a::WRONG_FILE_MACOS,
        _ => a::WRONG_FILE_LINUX,
    };
    assert_eq!(a::check_file(&text.to_string_lossy()), wrong);
    let fake = dir.join(format!("fake{}", a::test_addons::suffix()));
    std::fs::write(&fake, "not a library at all").unwrap();
    let system = realhires::vsthost::system_name(realhires::vsthost::app_system()).to_string();
    assert_eq!(a::check_file(&fake.to_string_lossy()), a::not_a_library(&system));
}

#[test]
fn every_test_add_on_is_checked_in_a_process_of_its_own() {
    let Some(built) = built("probe") else { return };
    let m = a::probe(&built["good"], child_command, Duration::from_secs(60)).unwrap();
    assert_eq!((m.id.as_str(), m.name.as_str(), m.version.as_str()), ("test.echo", "Test Echo", "1.2"));
    assert_eq!(m.commands.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Count the songs", "Copy with prefix", "Tell the status", "Play the next song"]);
    assert_eq!(m.settings.len(), 3);
    assert_eq!(a::probe(&built["crash"], child_command, Duration::from_secs(60)).unwrap_err(), a::CRASHED);
    assert_eq!(a::probe(&built["hang"], child_command, Duration::from_secs(2)).unwrap_err(), a::hung(2));
    assert_eq!(a::probe(&built["noentry"], child_command, Duration::from_secs(60)).unwrap_err(), a::NO_ENTRY);
    assert_eq!(a::probe(&built["badapi"], child_command, Duration::from_secs(60)).unwrap_err(), a::wrong_api(99));
    assert_eq!(a::probe(&built["badinfo"], child_command, Duration::from_secs(60)).unwrap_err(), a::bad_info(a::BAD_ID));
    assert_eq!(a::probe(&built["refuse"], child_command, Duration::from_secs(60)).unwrap_err(), a::NO_ADDON);
    let gain = a::probe(&built["gain"], child_command, Duration::from_secs(60)).unwrap();
    assert!(gain.dsp && !m.dsp, "the second batch: an add-on that processes the sound says so");
    // the same answers in this process for the add-ons that do not crash or hang
    assert_eq!(a::probe_here(&built["good"]).unwrap(), m);
    assert_eq!(a::probe_here(&built["noentry"]).unwrap_err(), a::NO_ENTRY);
}

fn wait(addons: &mut Addons, what: &str, mut done: impl FnMut(&mut Addons, &[Happening]) -> bool) -> Vec<Happening> {
    let end = Instant::now() + Duration::from_secs(30);
    let mut all = vec![];
    loop {
        let got = addons.poll();
        all.extend(got);
        if done(addons, &all) {
            return all;
        }
        assert!(Instant::now() < end, "{what}: {all:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn answer_of(h: &[Happening]) -> Option<(String, Value)> {
    h.iter().find_map(|x| match x {
        Happening::Answer { name, answer, .. } => Some((name.clone(), answer.clone())),
        _ => None,
    })
}

fn song(title: &str) -> Value {
    Obj::new().put("path", format!("/music/{title}.flac")).put("title", title).put("artist", "Ada").build()
}

#[test]
fn installed_add_ons_run_answer_commands_and_follow_playback() {
    let Some(built) = built("run") else { return };
    let dir = tmp("run");
    let manifest = a::probe(&built["good"], child_command, Duration::from_secs(60)).unwrap();
    let mut addons = Addons::open(&dir);
    assert!(addons.entries.is_empty());
    let said = addons.install(&built["good"], manifest.clone()).unwrap();
    assert_eq!(said, a::installed("Test Echo"));
    let e = addons.entry("test.echo").unwrap().clone();
    assert!(e.on && e.file.starts_with("test.echo-") && e.file.ends_with(a::test_addons::suffix()), "{e:?}");
    assert!(dir.join(&e.file).is_file(), "copied into the add-ons folder");
    assert_eq!(json::dumps(&e.settings, json::Style::COMPACT), r#"{"prefix":"> ","loud":false,"level":3.0}"#);
    assert!(dir.join(a::GUARD_FILE).exists() || addons.status("test.echo") == Status::Running, "the guard while it starts");
    wait(&mut addons, "the start", |a, _| a.status("test.echo") == Status::Running);
    assert!(!addons.busy() && !dir.join(a::GUARD_FILE).exists(), "the guard goes once every add-on started");
    assert_eq!(addons.commands().len(), 4);
    assert_eq!(addons.commands()[0], ("test.echo".into(), "Test Echo".into(), "count".into(), "Count the songs".into()));

    // a command with the chosen songs, and its answer
    assert!(addons.command("test.echo", "count", vec![song("Dawn"), song("Noon")]));
    let got = wait(&mut addons, "the count", |_, h| answer_of(h).is_some());
    let (name, answer) = answer_of(&got).unwrap();
    assert_eq!(name, "Test Echo");
    assert_eq!(answer.get("notice").and_then(Value::as_str), Some("2 songs: Dawn, Noon"));
    assert!(addons.command("test.echo", "copy", vec![song("Dawn"), song("Noon")]));
    let got = wait(&mut addons, "the copy", |_, h| answer_of(h).is_some());
    assert_eq!(answer_of(&got).unwrap().1.get("clipboard").and_then(Value::as_str), Some("> Dawn\n> Noon"));

    // a setting: kept, checked, and told to the add-on
    addons.set_setting("test.echo", "prefix", Value::Str("* ".into()));
    addons.set_setting("test.echo", "level", Value::Int(99));
    addons.set_setting("test.echo", "nothing", Value::Int(1));
    let e = addons.entry("test.echo").unwrap();
    assert_eq!(json::dumps(&e.settings, json::Style::COMPACT), r#"{"prefix":"* ","loud":false,"level":10.0}"#);
    assert!(addons.command("test.echo", "copy", vec![song("Dusk")]));
    let got = wait(&mut addons, "the copy after the setting", |_, h| answer_of(h).is_some());
    assert_eq!(answer_of(&got).unwrap().1.get("clipboard").and_then(Value::as_str), Some("* Dusk"));
    let saved = std::fs::read_to_string(dir.join(a::STATE_FILE)).unwrap();
    assert!(saved.contains("\"prefix\": \"* \""), "{saved}");

    // playback: each change is told once; now_playing and settings answer the add-on's requests
    addons.playback("playing", song("Dawn"), 1.0);
    addons.playback("playing", song("Dawn"), 2.0);
    addons.playback("paused", song("Dawn"), 2.5);
    addons.playback("playing", song("Noon"), 0.0);
    assert!(addons.command("test.echo", "status", vec![]));
    let got = wait(&mut addons, "the status", |_, h| answer_of(h).is_some());
    let notice = answer_of(&got).unwrap().1.get("notice").and_then(Value::as_str).unwrap().to_string();
    assert!(notice.starts_with("playing Noon, prefix * , plays ") && notice.ends_with('2'), "{notice}");

    // a request that needs the app comes through poll()
    assert!(addons.command("test.echo", "next", vec![]));
    let got = wait(&mut addons, "the request", |_, h| h.iter().any(|x| matches!(x, Happening::Request { .. })));
    let req = got
        .iter()
        .find_map(|x| match x {
            Happening::Request { name, request } => Some((name.clone(), request.clone())),
            _ => None,
        })
        .unwrap();
    assert_eq!((req.0.as_str(), req.1.call.as_str(), req.1.addon.as_str()), ("Test Echo", "next", "test.echo"));

    // off: no commands; on again: it starts again
    addons.set_on("test.echo", false);
    assert_eq!(addons.status("test.echo"), Status::Off);
    assert!(addons.commands().is_empty() && !addons.command("test.echo", "count", vec![]));
    assert!(std::fs::read_to_string(dir.join(a::STATE_FILE)).unwrap().contains("\"on\": false"));
    addons.set_on("test.echo", true);
    wait(&mut addons, "the start again", |a, _| a.status("test.echo") == Status::Running);

    // the list is the same at the next start, and the add-on starts again
    addons.shutdown(Duration::from_secs(2));
    let mut again = Addons::open(&dir);
    assert_eq!(again.entries.len(), 1);
    assert!(again.note.is_empty());
    again.start();
    wait(&mut again, "the start at the next start", |a, _| a.status("test.echo") == Status::Running);

    // installing it again updates it in place and keeps its settings
    let said = again.install(&built["good"], manifest).unwrap();
    assert_eq!(said, a::updated("Test Echo", "1.2"));
    assert_eq!(again.entries.len(), 1);
    assert_eq!(again.entry("test.echo").unwrap().settings.get("prefix"), Some(&Value::Str("* ".into())));
    wait(&mut again, "the start after the update", |a, _| a.status("test.echo") == Status::Running);

    // removing it deletes its file
    let file = dir.join(&again.entry("test.echo").unwrap().file);
    again.remove("test.echo");
    assert!(again.entries.is_empty() && again.commands().is_empty());
    if !cfg!(windows) {
        // (Windows keeps a loaded library's file: it goes at a later start, `clean_folder`)
        assert!(!file.exists(), "the file is deleted");
    }
    assert!(std::fs::read_to_string(dir.join(a::STATE_FILE)).unwrap().contains("\"addons\": []"));
}

fn state_with(dir: &std::path::Path, file: &str, manifest: &Manifest, on: bool) {
    let data = Obj::new()
        .put("version", 1i64)
        .put(
            "addons",
            Value::Array(vec![Obj::new()
                .put("file", file)
                .put("on", on)
                .put("settings", Obj::new().build())
                .put("manifest", manifest.to_json())
                .build()]),
        )
        .build();
    std::fs::write(dir.join(a::STATE_FILE), json::dumps(&data, json::Style::PRETTY)).unwrap();
}

#[test]
fn a_start_that_crashed_switches_the_add_ons_off_and_one_that_fails_says_why() {
    let Some(built) = built("guard") else { return };
    let manifest = a::probe_here(&built["good"]).unwrap();
    let ext = a::test_addons::suffix();

    // the guard of a start that crashed: every add-on is off, and the note says why
    let dir = tmp("guard");
    let file = format!("test.echo-0000abcd{ext}");
    std::fs::copy(&built["good"], dir.join(&file)).unwrap();
    state_with(&dir, &file, &manifest, true);
    std::fs::write(dir.join(a::GUARD_FILE), "starting add-ons\n").unwrap();
    let mut addons = Addons::open(&dir);
    assert_eq!(addons.note, a::GUARD_OFF);
    assert!(!addons.entries[0].on && !dir.join(a::GUARD_FILE).exists());
    addons.start();
    assert_eq!(addons.status("test.echo"), Status::Off, "nothing starts");
    addons.set_on("test.echo", true);
    assert!(addons.note.is_empty(), "switching one on again clears the note");
    wait(&mut addons, "the start", |a, _| a.status("test.echo") == Status::Running);
    addons.shutdown(Duration::from_secs(2));

    // an add-on whose file no longer starts: it fails with the reason, the app is told once
    let dir = tmp("fails");
    let file = format!("test.echo-0000beef{ext}");
    std::fs::copy(&built["badapi"], dir.join(&file)).unwrap();
    state_with(&dir, &file, &manifest, true);
    let mut addons = Addons::open(&dir);
    addons.start();
    let got = wait(&mut addons, "the failed start", |_, h| h.iter().any(|x| matches!(x, Happening::Failed(_))));
    assert!(got.contains(&Happening::Failed(a::start_failed("Test Echo", &a::wrong_api(99)))), "{got:?}");
    assert_eq!(addons.status("test.echo"), Status::Failed(a::wrong_api(99)));
    assert!(addons.commands().is_empty() && !dir.join(a::GUARD_FILE).exists());

    // a file replaced by another add-on is not started under the old one's name
    let dir = tmp("changed");
    let mut other = manifest.clone();
    other.id = "someone.else".into();
    let file = format!("someone.else-0000cafe{ext}");
    std::fs::copy(&built["good"], dir.join(&file)).unwrap();
    state_with(&dir, &file, &other, true);
    let mut addons = Addons::open(&dir);
    addons.start();
    wait(&mut addons, "the changed file", |a, _| a.status("someone.else") == Status::Failed(a::CHANGED.into()));
}

#[test]
fn the_folder_keeps_only_the_files_of_installed_add_ons() {
    let ext = a::test_addons::suffix();
    let dir = tmp("clean");
    let manifest = Manifest::parse(r#"{"id": "kept.one", "name": "Kept"}"#).unwrap();
    let kept = format!("kept.one-12345678{ext}");
    for f in [kept.clone(), format!("old.one-9abcdef0{ext}"), format!("mine{ext}"), "notes.txt".into(), format!("x-123{ext}")] {
        std::fs::write(dir.join(f), "x").unwrap();
    }
    state_with(&dir, &kept, &manifest, false);
    let addons = Addons::open(&dir);
    assert_eq!(addons.entries.len(), 1);
    let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    // (2.38.1: and the list's backup, made as it was read)
    let backup = format!("{}.bak", a::STATE_FILE);
    let mut want = vec![kept, format!("mine{ext}"), "notes.txt".to_string(), format!("x-123{ext}"), a::STATE_FILE.to_string(), backup];
    want.sort();
    assert_eq!(left, want, "only an old add-on file of this list's own naming is deleted");
    // a damaged list or entry is left out
    std::fs::write(dir.join(a::STATE_FILE), r#"{"addons": [{"file": "../evil.so", "on": true, "manifest": {"id": "e", "name": "E"}}, 7]}"#).unwrap();
    assert!(Addons::open(&dir).entries.is_empty());
    std::fs::write(dir.join(a::STATE_FILE), "not json").unwrap();
    assert!(Addons::open(&dir).entries.is_empty());
}

#[test]
fn the_player_answers_the_add_ons_requests() {
    let b = a::Bridge::default();
    let v = b.answer("x", r#"{"call": "version"}"#);
    assert_eq!(v.get("api").and_then(Value::as_i64), Some(a::API_VERSION as i64));
    assert_eq!(v.get("player").and_then(Value::as_str), Some(realhires::VERSION));
    let now = b.answer("x", r#"{"call": "now_playing"}"#);
    assert_eq!(now.get("state").and_then(Value::as_str), Some("stopped"));
    assert!(b.answer("x", r#"{"call": "fly"}"#).get("error").is_some());
    assert!(b.answer("x", "nonsense").get("error").is_some());
    assert!(b.answer("x", r#"{"call": "notify"}"#).get("error").is_some(), "notify needs a text");
    assert_eq!(b.answer("x", r#"{"call": "notify", "text": "Hello"}"#).get("ok"), Some(&Value::Bool(true)));
    assert_eq!(b.answer("x", r#"{"call": "play_pause"}"#).get("ok"), Some(&Value::Bool(true)));
    let reqs = b.take_requests();
    assert_eq!(reqs.iter().map(|r| (r.call.as_str(), r.text.as_str())).collect::<Vec<_>>(), [("notify", "Hello"), ("play_pause", "")]);
    assert!(b.take_requests().is_empty());
    for c in a::CALLS {
        assert!(b.answer("x", &format!(r#"{{"call": "{c}", "text": "t", "settings": {{}}, "output": "", "seconds": 5}}"#)).get("error").is_none(), "{c}");
    }
}

#[test]
fn an_add_on_says_how_long_it_waits_for_a_touch_252() {
    let b = a::Bridge::default();
    let after = |seconds: &str| {
        let v = b.answer("x", &format!(r#"{{"call": "idle_after"{seconds}}}"#));
        (v.get("error").is_none(), b.idle_after("x"))
    };
    assert_eq!(after(""), (false, None), "it needs the seconds");
    assert_eq!(after(r#", "seconds": 180"#), (true, Some(180.0)));
    assert_eq!(after(r#", "seconds": 0.2"#), (true, Some(1.0)));
    assert_eq!(after(r#", "seconds": 1e9"#), (true, Some(86_400.0)));
    assert_eq!(after(r#", "seconds": 0"#), (true, None));
}

/// Android 1.17: an add-on asks for the phone's microphone, and for the lyrics of a song that is on
/// another computer.
#[test]
fn a_phone_has_a_microphone_and_songs_from_elsewhere_117() {
    let b = a::Bridge::default();
    let allowed = |ask: &str| b.answer("x", &format!(r#"{{"call": "microphone"{ask}}}"#)).get("allowed").cloned();
    assert_eq!(allowed(""), Some(Value::Bool(true)), "a computer has no such question");
    let asked = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let heard = asked.clone();
    b.set_microphone(std::sync::Arc::new(move |ask| {
        heard.lock().unwrap().push(ask);
        ask == Some(true)
    }));
    let all = ["", r#", "ask": false"#, r#", "ask": "once""#, r#", "ask": true"#].map(allowed);
    assert_eq!(all, [false, false, false, true].map(|x| Some(Value::Bool(x))));
    assert_eq!(*asked.lock().unwrap(), [None, None, Some(false), Some(true)]);

    let dir = tmp("far");
    let here = dir.join("here.flac");
    std::fs::write(dir.join("here.lrc"), "[00:01.00]Here\n").unwrap();
    let here = here.to_string_lossy().into_owned();
    let data = |path: &str| {
        let v = b.answer("x", &json::dumps(&Obj::new().put("call", "song_data").put("path", path).build(), json::Style::COMPACT));
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        assert!(text("ffmpeg").is_some_and(|f| !f.is_empty()));
        (text("lyrics").unwrap(), text("lyrics_error"))
    };
    assert_eq!(data(&here), ("[00:01.00]Here\n".into(), None));
    b.set_far_lyrics(Some(std::sync::Arc::new(|path: &str| match path {
        "http://pc/1.flac" => Some(Ok("[00:01.00]There\n".into())),
        "http://pc/2.flac" => Some(Err("The computer does not answer.".into())),
        _ => None,
    })));
    assert_eq!(data("http://pc/1.flac"), ("[00:01.00]There\n".into(), None));
    assert_eq!(data("http://pc/2.flac"), (String::new(), Some("The computer does not answer.".into())));
    assert_eq!(data(&here).0, "[00:01.00]Here\n");
    b.set_far_lyrics(None);
    assert_eq!(data("http://pc/2.flac"), (String::new(), None));
}

/// 2.50: an add-on lists the output devices and chooses one of them.
#[test]
fn the_player_tells_its_outputs_and_takes_one() {
    let b = a::Bridge::default();
    let outputs = || {
        let v = b.answer("x", r#"{"call": "sound_outputs"}"#);
        let names: Vec<String> = v.get("outputs").and_then(Value::as_array).unwrap().iter().filter_map(Value::as_str).map(str::to_string).collect();
        (names, v.get("output").and_then(Value::as_str).unwrap().to_string())
    };
    assert_eq!(outputs(), (vec![String::new()], String::new()), "the system's default is always there");
    b.set_outputs(std::sync::Arc::new(|| vec!["Speakers".into(), "Headphones".into()]));
    b.set_output("Speakers");
    assert_eq!(outputs(), (vec![String::new(), "Speakers".into(), "Headphones".into()], "Speakers".to_string()));
    for wrong in [r#"{"call": "sound_output"}"#, r#"{"call": "sound_output", "output": "Kitchen"}"#] {
        assert!(b.answer("x", wrong).get("error").is_some(), "{wrong}");
    }
    assert!(b.take_requests().is_empty());
    assert_eq!(b.answer("x", r#"{"call": "sound_output", "output": "Headphones"}"#).get("ok"), Some(&Value::Bool(true)));
    let r = b.take_requests();
    assert_eq!((r.len(), r[0].call.as_str(), r[0].data.get("output").and_then(Value::as_str)), (1, "sound_output", Some("Headphones")));
}

/// Second batch: an add-on that says `"dsp": true` processes the samples the player gives
/// its chain (`Addons::audio()`), a change of its settings makes a new chain, and once it is
/// switched off the chain leaves the samples alone.
#[test]
fn add_ons_that_process_the_sound() {
    let Some(built) = built("audio") else { return };
    let dir = tmp("audio");
    let mut addons = Addons::open(&dir);
    assert!(addons.audio().is_none(), "no add-on, no chain");
    for kind in ["good", "gain"] {
        let m = a::probe(&built[kind], child_command, Duration::from_secs(60)).unwrap();
        addons.install(&built[kind], m).unwrap();
    }
    wait(&mut addons, "the starts", |a, _| a.status("test.echo") == Status::Running && a.status("test.gain") == Status::Running);
    assert!(addons.processes_sound("test.gain") && !addons.processes_sound("test.echo"));
    let chain = addons.audio().expect("the gain add-on processes the sound");
    assert_eq!(chain.names(), ["Test Gain"]);
    assert!(std::sync::Arc::ptr_eq(&chain, &addons.audio().unwrap()), "the same chain while nothing changes");

    // its level (0.5 at first) on stereo samples, with NaN made silent and an infinity full scale
    let mut x = vec![1.0f32, -1.0, 0.5, 0.25, f32::NAN, f32::INFINITY, 0.0];
    chain.process(&mut x, 2, 44_100);
    assert_eq!(x, [0.5, -0.5, 0.25, 0.125, 0.0, 1.0, 0.0], "the odd sample at the end is left alone");
    assert!(addons.command("test.gain", "calls", vec![]));
    let got = wait(&mut addons, "the calls", |_, h| answer_of(h).is_some());
    assert_eq!(answer_of(&got).unwrap().1.get("notice").and_then(Value::as_str), Some("1 calls, 2 channels at 44100 Hz"));

    // a setting of a sound add-on: a new chain (the song restarts), and the add-on hears it
    addons.set_setting("test.gain", "level", Value::Float(0.25));
    let again = addons.audio().unwrap();
    assert!(again.version != chain.version, "a new chain for the new setting");
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let mut y = vec![1.0f32; 4];
        again.process(&mut y, 2, 48_000);
        if y == [0.25; 4] {
            break;
        }
        assert!(Instant::now() < end, "the new level is never heard: {y:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
    // a setting of an add-on that does not process the sound changes nothing here
    addons.set_setting("test.echo", "prefix", Value::Str("# ".into()));
    assert_eq!(addons.audio().unwrap().version, again.version);

    // switched off: no chain, and the chain given out before does nothing any more
    addons.set_on("test.gain", false);
    assert!(addons.audio().is_none() && !addons.processes_sound("test.gain"));
    let mut z = vec![1.0f32; 4];
    again.process(&mut z, 2, 48_000);
    assert_eq!(z, [1.0; 4]);
    assert!(again.names().is_empty());
    // on again: a new chain
    addons.set_on("test.gain", true);
    wait(&mut addons, "the start again", |a, _| a.status("test.gain") == Status::Running);
    assert!(addons.audio().is_some_and(|c| c.version > again.version));
    addons.shutdown(Duration::from_secs(2));
    assert!(addons.audio().is_none());
}

/// 2.44: an add-on with a stage: opened by its command with the songs to play, asked for each
/// picture; its sound is processed only while it says so, and it knows the song and the second
/// of the samples it gets; what it saves becomes its settings.
#[test]
fn an_add_on_with_a_stage() {
    use realhires::addonstage::{self as s, Moment, Shape, Wish};
    let Some(built) = built("stage") else { return };
    let dir = tmp("stage");
    let mut addons = Addons::open(&dir);
    let m = a::probe(&built["stage"], child_command, Duration::from_secs(60)).unwrap();
    assert!(m.stage && m.dsp && !m.window);
    addons.install(&built["stage"], m).unwrap();
    wait(&mut addons, "the start", |a, _| a.status("test.stage") == Status::Running);
    // (the sound goes by it, bit-perfect, until its stage opens)
    wait(&mut addons, "no sound", |a, _| a.audio().is_none());

    let song = a::path_json("/music/one.flac");
    assert!(addons.command("test.stage", "open", vec![song.clone()]));
    let got = wait(&mut addons, "the stage's opening", |_, h| answer_of(h).is_some());
    let answer = answer_of(&got).unwrap().1;
    assert_eq!((s::wish(&answer), s::songs_to_play(&answer)), (Some(Wish::Open), vec!["/music/one.flac".to_string()]));

    let frame = Moment {
        width: 1000.0,
        height: 600.0,
        song,
        state: "playing",
        position: 3.0,
        duration: 60.0,
        ended: false,
        full_screen: false,
        scroll: vec![],
        songs: Value::Null,
        by_idle: false,
        untouched: 0.0,
        in_front: true,
        video: "none",
        video_file: None,
    };
    assert!(addons.send("test.stage", &s::frame_json(&frame), a::Want::Everything));
    let got = wait(&mut addons, "the picture", |a, h| answer_of(h).is_some() && a.audio().is_some());
    let Some(Wish::Show(stage)) = s::wish(&answer_of(&got).unwrap().1) else { panic!("{got:?}") };
    assert!(stage.hold && stage.controls.len() == 4 && stage.shapes.len() == 5);
    assert!(stage.shapes.iter().any(|x| matches!(x, Shape::Text { text, .. } if text.contains("is playing, nothing yet, mic Left"))), "{stage:?}");

    let chain = addons.audio().unwrap();
    chain.at("/music/one.flac", 12.5);
    let mut x = vec![1.0f32; 8];
    chain.process(&mut x, 2, 44_100);
    assert_eq!(x, [0.25; 8]);
    assert!(addons.command("test.stage", "heard", vec![]));
    let got = wait(&mut addons, "what it heard", |_, h| answer_of(h).is_some());
    assert_eq!(answer_of(&got).unwrap().1.get("notice").and_then(Value::as_str), Some("12.500 of /music/one.flac"));

    addons.send("test.stage", &realhires::addonwindow::input_json("level", Value::Float(4.0)), a::Want::Nothing);
    wait(&mut addons, "the setting", |a, _| a.entry("test.stage").unwrap().settings.get("level") == Some(&Value::Float(4.0)));
    addons.send("test.stage", &s::closed_json(), a::Want::Nothing);
    wait(&mut addons, "no sound again", |a, _| a.audio().is_none());
    addons.shutdown(Duration::from_secs(2));
    // (kept for the next start)
    assert_eq!(Addons::open(&dir).entry("test.stage").unwrap().settings.get("level"), Some(&Value::Float(4.0)));
}

/// 2.7.0: an add-on file the user puts into the add-ons folder (as themes go into theirs) is
/// found, remembered once asked about, and installing it takes it out of the folder.
#[test]
fn add_on_files_put_into_the_folder_are_found() {
    let Some(built) = built("found") else { return };
    let dir = tmp("found");
    std::fs::create_dir_all(&dir).unwrap();
    let ext = a::test_addons::suffix();
    let dropped = dir.join(format!("My Echo{ext}"));
    std::fs::copy(&built["good"], &dropped).unwrap();
    std::fs::write(dir.join("notes.txt"), "not an add-on").unwrap();
    std::fs::write(dir.join(format!(".hidden{ext}")), "x").unwrap();
    let mut addons = Addons::open(&dir);
    let found = addons.found();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].file.as_str(), found[0].asked), (format!("My Echo{ext}").as_str(), false));
    assert_eq!(std::path::Path::new(&found[0].path), dropped.as_path());
    // asked once: remembered in addons.json, also after the player starts again
    addons.mark_asked(&found[0]);
    assert!(addons.found()[0].asked);
    drop(addons);
    let mut addons = Addons::open(&dir);
    assert!(addons.found()[0].asked, "the question is not asked again at the next start");
    // installed: the list's copy stays, the file put there goes
    let path = addons.found()[0].path.clone();
    let m = a::probe(&path, child_command, Duration::from_secs(60)).unwrap();
    assert_eq!(addons.install(&path, m).unwrap(), a::installed("Test Echo"));
    assert!(!dropped.exists() && addons.found().is_empty());
    assert!(dir.join(&addons.entries[0].file).is_file());
    assert!(dir.join("notes.txt").is_file(), "other files are left alone");
    wait(&mut addons, "the start", |a, _| a.status("test.echo") == Status::Running);
    addons.shutdown(Duration::from_secs(2));
}

#[test]
fn an_add_on_with_a_window_shows_it_and_asks_for_transitions_242() {
    let Some(built) = built("decks") else { return };
    let mut addons = Addons::open(&tmp("decks"));
    let manifest = a::probe_here(&built["decks"]).unwrap();
    assert!(manifest.window && Manifest::from_json(&manifest.to_json()).unwrap().window, "it is kept with the add-on");
    addons.install(&built["decks"], manifest).unwrap();
    wait(&mut addons, "the start", |a, _| a.status("test.decks") == Status::Running);
    let answers = |h: &[Happening]| -> Vec<(Value, bool)> {
        h.iter().filter_map(|x| match x { Happening::Answer { answer, update, .. } => Some((answer.clone(), *update)), _ => None }).collect()
    };
    addons.playback("playing", song("Dawn"), 1.0);
    assert!(addons.send("test.decks", &realhires::addonwindow::window_json("open"), a::Want::Everything));
    let got = wait(&mut addons, "the window", |_, h| !answers(h).is_empty());
    let (answer, update) = answers(&got).remove(0);
    let Some(realhires::addonwindow::Wish::Show(w)) = realhires::addonwindow::wish(&answer) else { panic!("{answer:?}") };
    assert_eq!((w.title.as_str(), w.controls.len(), update), ("The decks", 6, false), "the control of a newer player is left out");

    // what the user does there, and the request that follows
    addons.send("test.decks", &realhires::addonwindow::input_json("next", song("Noon")), a::Want::Everything);
    addons.send("test.decks", &realhires::addonwindow::input_json("go", Value::Bool(true)), a::Want::Everything);
    let got = wait(&mut addons, "the request", |_, h| h.iter().any(|x| matches!(x, Happening::Request { .. })));
    let request = got.iter().find_map(|x| match x { Happening::Request { request, .. } => Some(request.clone()), _ => None }).unwrap();
    assert_eq!(request.call, "transition");
    let text = |key: &str| request.data.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    assert_eq!((text("path"), text("leaving")), ("/music/Noon.flac".into(), "/music/Dawn.flac".into()));
    assert_eq!(request.data.get("at").and_then(Value::as_f64), Some(2.0));

    // how it goes is told, and that answer only brings an open window up to date
    addons.poll();
    addons.tell_transition("test.decks", "refused", song("Noon"), a::SECOND_PASSED);
    let got = wait(&mut addons, "the answer", |_, h| answers(h).iter().any(|(_, update)| *update));
    let (answer, _) = answers(&got).into_iter().find(|(_, update)| *update).unwrap();
    assert!(json::dumps(&answer, json::Style::COMPACT).contains(&format!("it is refused {}", a::SECOND_PASSED)));
    assert_eq!(a::transition_json("set", Value::Null, "").get("error"), None);
}

/// 2.60: an add-on's remote on a paired device, over HTTP on 127.0.0.1: the device is told which
/// add-ons have one, gets the add-on's picture with the songs it wants and without this computer's
/// paths, and what the user does there reaches the add-on and, where it is for the player, the app.
#[test]
fn a_paired_device_works_an_add_ons_remote_260() {
    use realhires::addonremote::{Ask, Offered, Reply, NOT_THERE};
    use realhires::addonstage::{self as s, Shape, Wish};
    use realhires::musiclib::Track;
    use realhires::netshare::{self, song_hash};
    use realhires::remote::{self, Hub, Songs};
    let Some(built) = built("remote") else { return };
    let dir = tmp("remote");
    let mut addons = Addons::open(&dir);
    let m = a::probe(&built["remote"], child_command, Duration::from_secs(60)).unwrap();
    assert!(m.remote && m.stage && Manifest::from_json(&m.to_json()).unwrap() == m);
    addons.install(&built["remote"], m).unwrap();
    wait(&mut addons, "the start", |a, _| a.status("test.remote") == Status::Running);
    let plays = Obj::new().put("path", "/music/noon.flac").put("title", "Noon").put("duration", 100.0).build();
    addons.playback("playing", plays, 7.0);

    let track = |title: &str| Track { path: format!("/music/{}.flac", title.to_lowercase()), title: title.into(), artist: "Ada".into(), duration: 100.0, ..Default::default() };
    let hub = Hub::new("Office PC", vec![]);
    hub.set_songs(Songs::new(&[track("Noon"), track("Dawn"), track("Dusk")]));
    let ssdp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let cfg = remote::Config { port: 0, ssdp_port: ssdp, announce: false, udn: netshare::udn_for("addon-remote-test"), covers: None };
    let server = remote::Server::start(cfg, hub.clone()).unwrap();
    let base = format!("http://127.0.0.1:{}", server.port);
    let (token, ..) = remote::pair(&base, &hub.new_code(), "My phone", "phone-1").unwrap();
    // (a player that has not given its add-ons to the server offers none)
    assert_eq!(remote::addon(&base, &token, "test.remote", &Ask::default()).unwrap_err(), NOT_THERE);
    assert!(remote::status(&base, &token).unwrap().addons.is_empty());
    hub.set_addons(addons.bridge.clone());
    let offered = |open: bool| vec![Offered { id: "test.remote".into(), name: "Test Remote".into(), icon: "microphone".into(), open }];
    assert_eq!(remote::status(&base, &token).unwrap().addons, offered(false));

    // ---- the picture, made while the app itself does nothing
    let ask = |input: Vec<Value>, have: &str| Ask { width: 412.0, height: 760.0, language: "ja".into(), input, have: have.into(), ..Default::default() };
    let get = |a: Ask| remote::addon(&base, &token, "test.remote", &a).unwrap();
    let texts = |r: &Reply| -> Vec<String> {
        let shapes = &r.picture.as_ref().unwrap().shapes;
        let inner = shapes.iter().find_map(|s| if let Shape::Scroll { shapes, .. } = s { Some(shapes) } else { None }).unwrap();
        shapes.iter().chain(inner).filter_map(|s| if let Shape::Text { text, .. } = s { Some(text.clone()) } else { None }).collect()
    };
    let first = get(ask(vec![], ""));
    let t = texts(&first);
    assert!(t.contains(&"My phone in ja, closed, playing Noon".to_string()) && t.contains(&"Play Dawn of 3".to_string()), "{t:?}");
    assert_eq!((first.every, first.picture.as_ref().unwrap().background), (5.0, Some([16, 24, 40, 255])));
    let shapes = &first.picture.as_ref().unwrap().shapes;
    assert!(!shapes.iter().any(|s| matches!(s, Shape::Image { .. })), "no file of this computer");
    let covers = shapes.iter().find_map(|s| if let Shape::Scroll { shapes, .. } = s { shapes.iter().find_map(|s| if let Shape::Cover { song, .. } = s { Some(song.clone()) } else { None }) } else { None });
    assert_eq!(covers, Some(song_hash("/music/dawn.flac")), "a code, never a path");
    // the same again is not sent again
    let again = get(ask(vec![], &first.mark));
    assert!(again.picture.is_none() && again.mark == first.mark);

    // ---- what the user does there
    let typed = get(Ask { scroll: vec![("found".into(), 40.0)], ..ask(vec![json::parse(r#"{"key": "words", "value": "dus"}"#).unwrap(), s::moved_json("level", 0.25, false)], &first.mark) });
    let t = texts(&typed);
    assert!(t.contains(&"did level 0.25, moved 40".to_string()) && t.contains(&"Play Dusk of 1".to_string()), "{t:?}");
    assert_eq!(get(ask(vec![s::moved_json("tell", 1.0, false)], "")).notice, "Told on the device");
    // what is for the player comes to the app: a song to play, its stage
    get(ask(vec![json::parse(r#"{"key": "pick", "value": true}"#).unwrap(), json::parse(r#"{"key": "open", "value": true}"#).unwrap()], ""));
    let got = wait(&mut addons, "the song and the stage", |_, h| answer_of(h).is_some() && h.iter().any(|x| matches!(x, Happening::Request { .. })));
    assert_eq!(s::wish(&answer_of(&got).unwrap().1), Some(Wish::Open));
    let request = got.iter().find_map(|x| if let Happening::Request { request, .. } = x { Some(request.clone()) } else { None }).unwrap();
    assert_eq!((request.call.as_str(), request.data.get("path").and_then(Value::as_str)), ("play_song", Some("/music/dusk.flac")));
    addons.bridge.remotes.set_open("test.remote");
    assert_eq!(remote::status(&base, &token).unwrap().addons, offered(true));
    assert!(texts(&get(ask(vec![], ""))).iter().any(|t| t.contains("ja, open, playing")));

    // ---- only for paired devices, while they may control this player, and while it runs
    assert_eq!(remote::addon(&base, &"0".repeat(64), "test.remote", &Ask::default()).unwrap_err(), remote::NOT_PAIRED);
    assert_eq!(remote::addon(&base, &token, "test.other", &Ask::default()).unwrap_err(), NOT_THERE);
    hub.set_control(false);
    assert_eq!(remote::addon(&base, &token, "test.remote", &Ask::default()).unwrap_err(), remote::NOT_CONTROLLED);
    hub.set_control(true);
    addons.set_on("test.remote", false);
    assert!(remote::status(&base, &token).unwrap().addons.is_empty());
    assert_eq!(remote::addon(&base, &token, "test.remote", &Ask::default()).unwrap_err(), NOT_THERE);
    addons.set_on("test.remote", true);
    wait(&mut addons, "the start again", |a, _| a.status("test.remote") == Status::Running);
    assert_eq!(remote::status(&base, &token).unwrap().addons, offered(true));
    addons.shutdown(Duration::from_secs(2));
    assert!(remote::status(&base, &token).unwrap().addons.is_empty());
    server.stop();
}
