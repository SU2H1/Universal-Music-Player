//! Tag tools (2.5) against Python's answers (`rust/tools/gen_tagformat_vectors.py` →
//! `python_tagformat.json`): the pattern language, reading file names, safe file names,
//! the case functions, find and replace, every plan, the rename plan, the All Tags rows
//! and edits, `PlayQueue::rename_path()` and (from `python_playerstate.json`)
//! `PlayerState::rename_path()`.  The last test renames real files and edits the free
//! tags of a FLAC file made with FFmpeg (skipped without it).

use realhires::json::{self, Value};
use realhires::playerstate::PlayerState;
use realhires::playqueue::{PlayQueue, Song};
use realhires::probe::Tags;
use realhires::tagformat::{self as tf, FilePlan, Free, Item, PatternError};

fn load(name: &str) -> Value {
    let path = format!("{}/tests/{name}", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_array().unwrap()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_str().unwrap_or_else(|| panic!("{key} is no text"))
}

fn pairs(v: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> =
        v.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect();
    out.sort();
    out
}

fn sorted(mut v: Vec<(String, String)>) -> Vec<(String, String)> {
    v.sort();
    v
}

fn tags_of(v: &Value) -> Tags {
    v.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
}

fn error_of(v: &Value) -> Option<&str> {
    v.get("error").and_then(Value::as_str)
}

#[test]
fn patterns_format_as_in_python() {
    let data = load("python_tagformat.json");
    for case in arr(&data, "formats") {
        let got = tf::format_value(text(case, "pattern"), &tags_of(case.get("tags").unwrap()), text(case, "path"));
        assert_eq!(got.as_deref(), Ok(text(case, "out")), "{}", text(case, "pattern"));
    }
    for case in arr(&data, "format_errors") {
        let got = tf::compile_pattern(text(case, "pattern")).err().map(|e| e.0);
        assert_eq!(got.as_deref(), error_of(case), "{}", text(case, "pattern"));
    }
    let lists = data.get("lists").unwrap();
    assert_eq!(tf::field_list(), text(lists, "fields"));
    assert_eq!(tf::FUNCTION_LIST, text(lists, "functions"));
    assert_eq!(tf::name_field_list(), text(lists, "name_fields"));
    assert_eq!(tf::TEXT_FIELDS.to_vec(), strings(lists.get("text_fields").unwrap()));
    assert_eq!(tf::CASE_MODES.to_vec(), strings(lists.get("case_modes").unwrap()));
    assert_eq!(tf::CASE_MODES.map(tf::case_label).to_vec(), strings(lists.get("case_labels").unwrap()));
    assert_eq!(tf::ID3_NOTE, text(lists, "id3_note"));
    assert_eq!(tf::PROTECTED_NOTE, text(lists, "protected_note"));
    let Some(realhires::json::Value::Object(fields)) = lists.get("id3_fields") else { panic!("id3_fields") };
    let want: Vec<(String, String)> = fields.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect();
    assert_eq!(tf::ID3_FIELDS.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>(), want);
    assert_eq!((tf::id3_field("TPE2"), tf::id3_field("TXXX")), (Some("album_artist"), None));
}

#[test]
fn file_names_are_read_as_in_python() {
    let data = load("python_tagformat.json");
    for case in arr(&data, "names") {
        let pattern = tf::compile_name_pattern(text(case, "pattern")).unwrap();
        let got = tf::parse_name(&pattern, text(case, "path")).map(sorted);
        let want = case.get("out").filter(|v| !v.is_null()).map(pairs);
        assert_eq!(got, want, "{} on {}", text(case, "pattern"), text(case, "path"));
    }
    for case in arr(&data, "name_errors") {
        let got = tf::compile_name_pattern(text(case, "pattern")).err().map(|e| e.0);
        assert_eq!(got.as_deref(), error_of(case), "{}", text(case, "pattern"));
    }
}

#[test]
fn safe_names_case_and_replace_match_python() {
    let data = load("python_tagformat.json");
    for case in arr(&data, "safe") {
        let c = strings(case);
        assert_eq!(tf::safe_file_name(&c[0]), c[1], "{:?}", c[0]);
        assert!(c[1].len() <= tf::MAX_FILE_STEM);
    }
    for case in arr(&data, "case") {
        let c = strings(case);
        assert_eq!(tf::title_case(&c[0]), c[1], "title {:?}", c[0]);
        assert_eq!(tf::sentence_case(&c[0]), c[2], "sentence {:?}", c[0]);
        assert_eq!(tf::change_case("upper", &c[0]), c[3], "upper {:?}", c[0]);
        assert_eq!(tf::change_case("lower", &c[0]), c[4], "lower {:?}", c[0]);
    }
    for case in arr(&data, "replace") {
        let flag = |k: &str| case.get(k).unwrap().as_bool().unwrap();
        let got = tf::replace_text(text(case, "value"), text(case, "find"), text(case, "replacement"), flag("match_case"), flag("whole"));
        assert_eq!(got, text(case, "out"), "{case:?}");
    }
    for case in arr(&data, "song_tags") {
        let raw: Vec<(String, String)> = arr(case, "raw").iter().map(|p| (strings(p)[0].clone(), strings(p)[1].clone())).collect();
        let tags = tf::song_tags(&raw);
        assert_eq!(sorted(tags.clone()), pairs(case.get("out").unwrap()), "{raw:?}");
        assert_eq!(tf::current_value(&tags, "track"), text(case, "track"));
        assert_eq!(tf::current_value(&tags, "disc"), text(case, "disc"));
    }
}

fn items(data: &Value) -> Vec<Item> {
    arr(data, "items")
        .iter()
        .map(|it| {
            let it = it.as_array().unwrap();
            Item { path: it[0].as_str().unwrap().to_string(), tags: tags_of(&it[1]) }
        })
        .collect()
}

fn check_plan(got: Result<Vec<FilePlan>, PatternError>, case: &Value, what: &str) {
    let plans = match (got, error_of(case)) {
        (Err(e), want) => {
            assert_eq!(Some(e.0.as_str()), want, "{what}");
            return;
        }
        (Ok(_), Some(want)) => panic!("{what}: Python refused it ({want})"),
        (Ok(p), None) => p,
    };
    let want = arr(case, "out");
    assert_eq!(plans.len(), want.len(), "{what}");
    for (p, w) in plans.iter().zip(want) {
        assert_eq!(p.path, text(w, "path"), "{what}");
        assert_eq!(sorted(p.changes.clone()), pairs(w.get("changes").unwrap()), "{what}: changes of {}", p.path);
        assert_eq!(sorted(p.before.clone()), pairs(w.get("before").unwrap()), "{what}: before of {}", p.path);
        assert_eq!(p.skip, text(w, "skip"), "{what}: {}", p.path);
        assert_eq!(p.new_path, text(w, "new_path"), "{what}: {}", p.path);
        let sides: Vec<(String, String)> = arr(w, "sidecars").iter().map(|s| (strings(s)[0].clone(), strings(s)[1].clone())).collect();
        assert_eq!(p.sidecars, sides, "{what}: {}", p.path);
    }
    let rows: Vec<Vec<String>> = tf::plan_rows(&plans)
        .into_iter()
        .map(|r| vec![r.kind.to_string(), r.path, r.field, r.before, r.after])
        .collect();
    assert_eq!(rows, arr(case, "rows").iter().map(strings).collect::<Vec<_>>(), "{what}: rows");
    let (changing, skipped, total) = tf::plan_counts(&plans);
    let counts: Vec<i64> = arr(case, "counts").iter().map(|v| v.as_i64().unwrap()).collect();
    assert_eq!(vec![changing as i64, skipped as i64, total as i64], counts, "{what}: counts");
}

#[test]
fn every_plan_matches_python() {
    let data = load("python_tagformat.json");
    let items = items(&data);
    for case in arr(&data, "plans") {
        let args = case.get("args").unwrap();
        let what = format!("{} {args:?}", text(case, "op"));
        let flag = |k: &str| args.get(k).unwrap().as_bool().unwrap();
        let got = match text(case, "op") {
            "names" => tf::plan_from_names(&items, text(args, "pattern")),
            "set" => tf::plan_set_field(&items, text(args, "field"), text(args, "pattern")),
            "replace" => tf::plan_replace(
                &items,
                &strings(args.get("fields").unwrap()),
                text(args, "find"),
                text(args, "replacement"),
                flag("match_case"),
                flag("whole"),
            ),
            "case" => Ok(tf::plan_case(&items, &strings(args.get("fields").unwrap()), text(args, "mode"))),
            _ => Ok(tf::plan_numbers(&items, args.get("start").unwrap().as_i64().unwrap(), flag("total"), text(args, "disc"))),
        };
        check_plan(got, case, &what);
    }
    let existing = strings(data.get("existing").unwrap());
    for case in arr(&data, "renames") {
        let got = tf::plan_rename(&items, text(case, "pattern"), &existing, text(case, "playing"));
        check_plan(got, case, &format!("rename {:?}", text(case, "pattern")));
    }
    for case in arr(&data, "summaries") {
        let outcomes: Vec<tf::RenameOutcome> = arr(case, "outcomes")
            .iter()
            .map(|o| {
                let o = o.as_array().unwrap();
                tf::RenameOutcome {
                    path: "/m/x".into(),
                    new_path: "/m/y".into(),
                    ok: o[0].as_bool().unwrap(),
                    message: o[1].as_str().unwrap().to_string(),
                    sidecars: vec![],
                }
            })
            .collect();
        let (head, lines) = tf::rename_summary(&outcomes);
        assert_eq!(head, text(case, "head"));
        assert_eq!(lines, strings(case.get("lines").unwrap()));
    }
}

#[test]
fn the_queue_and_the_player_state_follow_a_renamed_file() {
    let data = load("python_tagformat.json");
    for case in arr(&data, "queue") {
        let library: Vec<Song> = "abcdef"
            .chars()
            .enumerate()
            .map(|(i, c)| Song {
                path: format!("/m/{c}.flac"),
                title: c.to_uppercase().to_string(),
                artist: "Artist".into(),
                album: "Album".into(),
                album_artist: String::new(),
                genre: "Rock".into(),
                disc: 1,
                track: i as i64 + 1,
                year: String::new(),
            })
            .collect();
        let context: Vec<String> = library.iter().map(|s| s.path.clone()).collect();
        let mut q = PlayQueue::new(library, context, "off", "off", 7);
        q.start("/m/a.flac");
        q.play_next(&["/m/f.flac".to_string(), "/m/c.flac".to_string()]);
        q.disliked.insert("/m/c.flac".to_string());
        let at = q.up_next(50).iter().position(|p| p == "/m/d.flac").unwrap();
        q.remove_upcoming(at);
        let ok = q.rename_path(text(case, "old"), text(case, "new"));
        let what = format!("{} -> {}", text(case, "old"), text(case, "new"));
        assert_eq!(ok, case.get("ok").unwrap().as_bool().unwrap(), "{what}");
        assert_eq!(q.current(), Some(text(case, "current")), "{what}");
        assert_eq!(q.order, strings(case.get("order").unwrap()), "{what}");
        assert_eq!(q.queued, strings(case.get("queued").unwrap()), "{what}");
        assert_eq!(q.context, strings(case.get("context").unwrap()), "{what}");
        assert_eq!(q.up_next(50), strings(case.get("up_next").unwrap()), "{what}");
        let set = |s: &std::collections::HashSet<String>| {
            let mut v: Vec<String> = s.iter().cloned().collect();
            v.sort();
            v
        };
        assert_eq!(set(&q.disliked), strings(case.get("disliked").unwrap()), "{what}");
        assert_eq!(set(&q.removed), strings(case.get("removed").unwrap()), "{what}");
        assert_eq!(q.library.iter().map(|s| s.path.clone()).collect::<Vec<_>>(), strings(case.get("library").unwrap()), "{what}");
    }
    let state = load("python_playerstate.json");
    let style = json::Style { indent: None, compact: false, ensure_ascii: false, sort_keys: true };
    for case in arr(&state, "renames") {
        let mut st = PlayerState::from_json(state.get("rename_state").unwrap());
        let changed = st.rename_path(text(case, "old"), text(case, "new"));
        let what = format!("{:?} -> {:?}", text(case, "old"), text(case, "new"));
        assert_eq!(changed, case.get("changed").unwrap().as_bool().unwrap(), "{what}");
        assert_eq!(json::dumps(&st.to_json(), style), json::dumps(case.get("out").unwrap(), style), "{what}");
    }
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn free_of(v: &Value) -> Vec<Free> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let e = e.as_array().unwrap();
            (e[0].as_i64().map(|i| i as usize), e[1].as_str().unwrap().to_string(), e[2].as_str().unwrap().to_string())
        })
        .collect()
}

fn rows_json(rows: &[tf::TagRow]) -> Vec<Vec<String>> {
    rows.iter().map(|r| vec![r.name.clone(), r.value.clone(), r.kind.to_string()]).collect()
}

#[test]
fn all_tags_rows_and_edits_match_python() {
    let data = load("python_tagformat.json");
    for case in arr(&data, "vorbis") {
        let comments: Vec<Vec<u8>> = strings(case.get("comments").unwrap()).iter().map(|h| unhex(h)).collect();
        assert_eq!(rows_json(&tf::vorbis_rows(&comments)), arr(case, "rows").iter().map(strings).collect::<Vec<_>>());
        for edit in arr(case, "edits") {
            let new = free_of(edit.get("new").unwrap());
            match tf::edit_vorbis(&comments, &new) {
                Ok(out) => {
                    let got: Vec<String> = out.iter().map(|c| hex(c)).collect();
                    assert_eq!(Some(got), edit.get("out").map(strings), "{new:?}");
                }
                Err(e) => assert_eq!(Some(e.0.as_str()), error_of(edit), "{new:?}"),
            }
        }
    }
    for case in arr(&data, "id3") {
        let major = case.get("major").unwrap().as_i64().unwrap() as u8;
        let frame = |f: &Value| -> realhires::embed::Frame {
            let f = strings(f);
            let (id, flags) = (f[0].as_bytes(), unhex(&f[1]));
            ([id[0], id[1], id[2], id[3]], [flags[0], flags[1]], unhex(&f[2]))
        };
        let frames: Vec<realhires::embed::Frame> = arr(case, "frames").iter().map(frame).collect();
        assert_eq!(rows_json(&tf::id3_rows(major, &frames)), arr(case, "rows").iter().map(strings).collect::<Vec<_>>(), "v2.{major}");
        for edit in arr(case, "edits") {
            let new = free_of(edit.get("new").unwrap());
            match tf::edit_id3(major, &frames, &new) {
                Ok(out) => {
                    let want: Vec<realhires::embed::Frame> = arr(edit, "out").iter().map(frame).collect();
                    assert_eq!(out, want, "v2.{major} {new:?}");
                }
                Err(e) => assert_eq!(Some(e.0.as_str()), error_of(edit), "v2.{major} {new:?}"),
            }
        }
    }
    for case in arr(&data, "kinds") {
        let c = strings(case);
        assert_eq!(tf::all_tags_kind(&c[0]), c[1]);
        assert_eq!(tf::other_note(&c[0]), c[2]);
    }
}

/// Renaming on the disk: never onto another file, lyrics files follow, a failure puts
/// everything back, the library's tables follow; and the free tags of a real FLAC file.
#[test]
fn files_are_renamed_safely_and_free_tags_are_written() {
    let dir = std::env::temp_dir().join(format!("realhires-tagformat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("REALHIRES_RESULTS", dir.join("results.sqlite"));
    std::env::set_var("REALHIRES_LIBRARY", dir.join("library.sqlite"));
    let p = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let write = |name: &str, body: &str| std::fs::write(dir.join(name), body).unwrap();
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();
    for (name, body) in [("01 one.flac", "ONE"), ("01 one.lrc", "one lyrics"), ("two.flac", "TWO"), ("two.txt", "two text"), ("One.flac", "OTHER"), ("three.flac", "THREE"), ("Three.lrc", "taken")] {
        write(name, body);
    }
    // move_file never replaces
    let err = tf::move_file(&p("two.flac"), &p("three.flac")).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(err.to_string(), "a file called three.flac is already there");
    assert_eq!((read("two.flac"), read("three.flac")), ("TWO".to_string(), "THREE".to_string()));

    // the library keeps things under the path in several tables
    let lib = realhires::musiclib::Library::open(None).unwrap();
    let track = realhires::musiclib::Track { path: p("01 one.flac"), title: "One".into(), duration: 100.0, ..Default::default() };
    let mut track = lib.put(&track); // dated now (2.6), and the date goes along with the rename
    assert!(track.added > 0);
    assert!(lib.add_play(&track, 1000.0, 60.0));
    drop(lib);
    {
        let db = rusqlite_open(&dir.join("library.sqlite"));
        db.execute_batch("CREATE TABLE IF NOT EXISTS loudness (path TEXT PRIMARY KEY, gain REAL); CREATE TABLE other (name TEXT)").unwrap();
        db.execute("INSERT INTO loudness VALUES (?1, -7.5)", [p("01 one.flac")]).unwrap();
        db.execute("INSERT INTO loudness VALUES (?1, 1.0)", [p("one (2).flac")]).unwrap(); // a row left behind under the new name
    }

    let items: Vec<Item> = [("01 one.flac", "one"), ("two.flac", "one"), ("three.flac", "song")]
        .iter()
        .map(|(n, t)| Item { path: p(n), tags: vec![("title".to_string(), t.to_string())] })
        .collect();
    let existing = tf::folder_paths(&items.iter().map(|i| i.path.clone()).collect::<Vec<_>>());
    assert!(existing.contains(&p("01 one.lrc")) && existing.contains(&p("One.flac")), "{existing:?}");
    let plans = tf::plan_rename(&items, "%title%", &existing, &p("three.flac")).unwrap();
    // "One.flac" is there, so the first song is "one (2)", and the second "one (3)"; the playing song stays
    assert_eq!(plans[0].new_path, p("one (2).flac"));
    assert_eq!(plans[0].sidecars, vec![(p("01 one.lrc"), p("one (2).lrc"))]);
    assert_eq!(plans[1].new_path, p("one (3).flac"));
    assert_eq!(plans[1].sidecars, vec![(p("two.txt"), p("one (3).txt"))]);
    assert_eq!(plans[2].skip, "This song is playing; a file is not renamed while it plays.");
    // a saved quality check result of the first song
    let cfg = realhires::settings::Settings::default();
    let skey = realhires::store::settings_key(&cfg);
    {
        let mut results = realhires::store::open_store(&cfg).unwrap();
        let r = realhires::verdict::FileResult::new(&p("01 one.flac"), realhires::verdict::Verdict::NotHires);
        assert!(results.put(&r, &skey, None, None));
    }
    // a file that appears under a planned name after the plan was made is not replaced, and the
    // song's lyrics file stays with it
    write("one (3).txt", "appeared");
    let mut steps = vec![];
    let out = tf::rename_files(&plans, |i, n, _| steps.push((i, n)), &String::new, Some(&cfg));
    assert_eq!(steps, vec![(0, 2), (1, 2), (2, 2)]);
    assert!(out[0].ok && out[0].new_path == p("one (2).flac") && out[0].sidecars == plans[0].sidecars, "{out:?}");
    assert!(!out[1].ok && out[1].new_path == p("two.flac"), "{out:?}");
    assert_eq!(out[1].message, "Could not rename two.flac: a file called one (3).txt is already there.");
    assert_eq!((read("one (2).flac"), read("one (2).lrc")), ("ONE".to_string(), "one lyrics".to_string()));
    assert!(!dir.join("01 one.flac").exists() && !dir.join("01 one.lrc").exists());
    assert_eq!((read("two.flac"), read("two.txt"), read("one (3).txt")), ("TWO".to_string(), "two text".to_string(), "appeared".to_string()));
    assert!(!dir.join("one (3).flac").exists(), "the song was put back");
    assert_eq!(read("One.flac"), "OTHER");
    assert_eq!(tf::rename_summary(&out).0, "Renamed 1 of 2 files.");
    // the song that plays is asked for again when the files are renamed
    let late = tf::plan_rename(&items[2..], "%title%", &tf::folder_paths(&[p("three.flac")]), "").unwrap();
    assert_eq!(late[0].new_path, p("song.flac"));
    let playing = p("three.flac");
    let out = tf::rename_files(&late, |_, _, _| {}, &|| playing.clone(), None);
    assert_eq!(out[0].message, "three.flac is playing, so it was not renamed.");
    assert!(dir.join("three.flac").exists());

    // the index, the play history and every other table with a path followed the first song
    let lib = realhires::musiclib::Library::open(None).unwrap();
    track.path = p("one (2).flac");
    assert_eq!(lib.tracks(), vec![track.clone()]);
    assert_eq!(lib.plays(0.0, None).iter().map(|x| x.path.clone()).collect::<Vec<_>>(), vec![p("one (2).flac")]);
    assert_eq!(lib.rename_path(&p("none.flac"), &p("x.flac")), 0);
    drop(lib);
    let db = rusqlite_open(&dir.join("library.sqlite"));
    let rows: Vec<(String, f64)> = {
        let mut st = db.prepare("SELECT path, gain FROM loudness").unwrap();
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        rows.flatten().collect()
    };
    assert_eq!(rows, vec![(p("one (2).flac"), -7.5)]);
    drop(db);

    // the saved result followed it too, as it was (not found again as a moved file)
    {
        let results = realhires::store::open_store(&cfg).unwrap();
        let found = results.lookup(&p("one (2).flac"), &skey, None).expect("the saved result under the new name");
        assert_eq!(found.saved.as_ref().map(|s| s.moved_from.clone()), Some(None));
        assert_eq!(results.rename_path(&p("01 one.flac"), &p("x.flac")), 0, "nothing is left under the old name");
    }

    // a name that differs only by the case of its letters is the file itself
    tf::move_file(&p("One.flac"), &p("ONE.flac")).unwrap();
    assert_eq!(read("ONE.flac"), "OTHER");

    // All Tags on a real FLAC file
    let ffmpeg = realhires::probe::tool("ffmpeg");
    if !std::process::Command::new(&ffmpeg).arg("-version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("ffmpeg not installed; the All Tags part is skipped");
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let song = p("tags.flac");
    let made = std::process::Command::new(&ffmpeg)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=1", "-ac", "2"])
        .args(["-metadata", "title=Old", "-metadata", "MOOD=calm", "-metadata", "LYRICS=[00:01.00] la", &song])
        .status()
        .unwrap()
        .success();
    assert!(made);
    let pcm = |path: &str| std::process::Command::new(&ffmpeg).args(["-v", "error", "-i", path, "-f", "s16le", "-"]).output().unwrap().stdout;
    let before = pcm(&song);
    let all = tf::read_all_tags(&song);
    assert_eq!(all.kind, "vorbis");
    let free: Vec<&tf::TagRow> = all.rows.iter().filter(|r| r.free()).collect();
    let find = |rows: &[tf::TagRow], name: &str| rows.iter().find(|r| r.name.eq_ignore_ascii_case(name)).map(|r| (r.value.clone(), r.kind));
    assert_eq!(find(&all.rows, "MOOD"), Some(("calm".to_string(), "text")));
    assert_eq!(find(&all.rows, "LYRICS"), Some((String::new(), "lyrics")));
    let mut new: Vec<Free> = free.iter().enumerate().map(|(i, r)| (Some(i), r.name.clone(), r.value.clone())).collect();
    let mood = new.iter().position(|(_, n, _)| n.eq_ignore_ascii_case("MOOD")).unwrap();
    new[mood].2 = "bright".into();
    new.retain(|(_, n, _)| !n.eq_ignore_ascii_case("encoder"));
    new.push((None, "my field".into(), "  a   value ".into()));
    let seen = free.len();
    // a stale view is refused, and so is a bad name
    assert!(tf::write_all_tags(&song, &new, seen + 1, None).message.contains("changed in the meantime"));
    let mut bad = new.clone();
    bad.push((None, "x=y".into(), "v".into()));
    let refused = tf::write_all_tags(&song, &bad, seen, None);
    assert!(!refused.ok && refused.message.starts_with("The tags of tags.flac could not be saved: A field's name"), "{refused:?}");
    assert_eq!(tf::read_all_tags(&song), all, "a refused edit leaves the file as it was");
    let saved = tf::write_all_tags(&song, &new, seen, None);
    assert!(saved.ok, "{saved:?}");
    let again = tf::read_all_tags(&song);
    assert_eq!(find(&again.rows, "MOOD"), Some(("bright".to_string(), "text")));
    assert_eq!(find(&again.rows, "MY FIELD"), Some(("a value".to_string(), "text")));
    assert_eq!(find(&again.rows, "LYRICS"), Some((String::new(), "lyrics")));
    assert_eq!(find(&again.rows, "encoder"), None);
    assert_eq!(find(&again.rows, "title"), Some(("Old".to_string(), "text")));
    assert_eq!(realhires::embed::embedded_lyrics(&song).0, "[00:01.00] la");
    assert_eq!(pcm(&song), before, "the audio is the same");
    let item = tf::read_item(&song);
    assert_eq!(tf::current_value(&item.tags, "title"), "Old");
    // other formats are shown only
    let wav = p("tags.wav");
    assert!(std::process::Command::new(&ffmpeg)
        .args(["-v", "error", "-y", "-i", &song, "-metadata", "title=Wave", &wav])
        .status()
        .unwrap()
        .success());
    let shown = tf::read_all_tags(&wav);
    assert_eq!(shown.kind, "other");
    assert!(!shown.writable() && shown.note.starts_with("WAV files are written through FFmpeg"), "{shown:?}");
    assert!(shown.rows.iter().all(|r| r.kind == "fixed") && shown.rows.iter().any(|r| r.value == "Wave"), "{shown:?}");
    assert!(!tf::write_all_tags(&wav, &[], 0, None).ok);
    let _ = std::fs::remove_dir_all(&dir);
}

fn rusqlite_open(path: &std::path::Path) -> rusqlite::Connection {
    rusqlite::Connection::open(path).unwrap()
}
