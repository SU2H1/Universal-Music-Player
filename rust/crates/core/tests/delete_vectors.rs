//! Deleting songs and Remove from Library (2.6, item 1ab) against Python's answers
//! (`rust/tools/gen_delete_vectors.py` → `python_delete.json`): the freedesktop.org
//! `.trashinfo` text and names, a song's own lyrics files, a folder left empty,
//! `PlayQueue::forget()` and `PlayerState::forget_song()`.

use realhires::json::{self, Value};
use realhires::playerstate::PlayerState;
use realhires::playqueue::{PlayQueue, Song};
use realhires::trash;

fn load() -> Value {
    let path = format!("{}/tests/python_delete.json", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_array().unwrap()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect()
}

fn opt(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

#[test]
fn trash_info_names_and_lyrics_files_are_pythons() {
    let v = load();
    assert_eq!(strings(v.get("sidecar_exts").unwrap()), trash::SIDECAR_EXTS);
    assert_eq!(strings(v.get("junk_names").unwrap()), trash::JUNK_NAMES);
    assert_eq!(strings(v.get("messages").unwrap()), trash::MESSAGES);
    assert_eq!(strings(v.get("bins").unwrap()), [trash::RECYCLE_BIN, trash::TRASH]);
    assert_eq!(v.get("info_suffix").unwrap().as_str().unwrap(), trash::INFO_SUFFIX);
    for case in arr(&v, "encode") {
        let c = case.as_array().unwrap();
        assert_eq!(trash::encode_path(c[0].as_str().unwrap()), c[1].as_str().unwrap(), "{c:?}");
    }
    for case in arr(&v, "dates") {
        let c = case.as_array().unwrap();
        let d: Vec<i64> = c[0].as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect();
        let got = trash::deletion_date(d[0] as i32, d[1] as u32, d[2] as u32, d[3] as u32, d[4] as u32, d[5] as u32);
        assert_eq!(got, c[1].as_str().unwrap(), "{c:?}");
    }
    for case in arr(&v, "info_texts") {
        let c = case.as_array().unwrap();
        assert_eq!(trash::info_text(c[0].as_str().unwrap(), c[1].as_str().unwrap()), c[2].as_str().unwrap());
    }
    for case in arr(&v, "names") {
        let c = case.as_array().unwrap();
        assert_eq!(trash::trash_name(c[0].as_str().unwrap(), c[1].as_i64().unwrap() as usize), c[2].as_str().unwrap());
    }
    for case in arr(&v, "values") {
        let c = case.as_array().unwrap();
        assert_eq!(trash::info_path_value(c[0].as_str().unwrap(), c[1].as_str()), c[2].as_str().unwrap(), "{c:?}");
    }
    for case in arr(&v, "sidecars") {
        let c = case.as_array().unwrap();
        let got = trash::own_sidecars(c[0].as_str().unwrap(), &strings(&c[1]), &strings(&c[2]));
        assert_eq!(got, strings(&c[3]), "{:?} going {:?}", c[0], c[2]);
    }
    for case in arr(&v, "empties") {
        let c = case.as_array().unwrap();
        assert_eq!(trash::left_empty(&strings(&c[0])), c[1].as_bool().unwrap(), "{c:?}");
    }
}

#[test]
fn deleted_songs_leave_the_queue_as_in_python() {
    let v = load();
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let songs: Vec<Song> = arr(&v, "songs")
        .iter()
        .map(|x| Song {
            path: s(x, "path"),
            title: s(x, "title"),
            artist: s(x, "artist"),
            album: s(x, "album"),
            album_artist: s(x, "album_artist"),
            genre: s(x, "genre"),
            disc: x.get("disc").unwrap().as_i64().unwrap(),
            track: x.get("track").unwrap().as_i64().unwrap(),
            year: String::new(),
        })
        .collect();
    let everything: Vec<String> = songs.iter().map(|x| x.path.clone()).collect();
    let ops = strings(v.get("forget_ops").unwrap());
    let runs = arr(&v, "forget_runs");
    assert_eq!(runs.len(), 6);
    for run in runs {
        let seed = run.get("seed").unwrap().as_i64().unwrap() as u64;
        let what = format!("{} {}", s(run, "shuffle"), s(run, "repeat"));
        let mut q = PlayQueue::new(songs.clone(), strings(run.get("context").unwrap()), &s(run, "shuffle"), &s(run, "repeat"), seed);
        q.disliked = strings(run.get("disliked").unwrap()).into_iter().collect();
        q.start(&s(run, "start"));
        let steps = arr(run, "steps");
        assert_eq!(steps.len(), ops.len());
        for (k, (op, want)) in ops.iter().zip(steps).enumerate() {
            let (name, arg) = op.split_once(':').unwrap_or((op.as_str(), ""));
            let pick = |arg: &str| -> Vec<String> {
                arg.split(',')
                    .map(|i| everything.get(i.parse::<usize>().unwrap()).cloned().unwrap_or_else(|| "/q/none.flac".into()))
                    .collect()
            };
            let result: Value = match name {
                "forget" => Value::Int(q.forget(&pick(arg)) as i64),
                "move_on" => {
                    let picked: Vec<String> = q.current().map(str::to_string).into_iter().collect();
                    q.forget(&picked);
                    let r = q.next(false);
                    q.forget(&picked);
                    r.map(Value::Str).unwrap_or(Value::Null)
                }
                other => {
                    let got = match other {
                        "next" => q.next(false),
                        "auto" => q.next(true),
                        "prev" => q.previous(),
                        "play_next" => {
                            q.play_next(&pick(arg));
                            q.current().map(str::to_string)
                        }
                        "add" => {
                            q.add_to_queue(&pick(arg));
                            q.current().map(str::to_string)
                        }
                        "set_shuffle" => {
                            q.set_shuffle(arg);
                            q.current().map(str::to_string)
                        }
                        _ => {
                            q.set_repeat(arg);
                            q.current().map(str::to_string)
                        }
                    };
                    got.map(Value::Str).unwrap_or(Value::Null)
                }
            };
            let at = format!("{what} step {k} {op}");
            assert_eq!(format!("{result:?}"), format!("{:?}", want.get("result").unwrap()), "{at}");
            assert_eq!(q.current().map(str::to_string), opt(want.get("current").unwrap()), "{at}");
            assert_eq!(q.up_next(30), strings(want.get("up_next").unwrap()), "{at}");
            assert_eq!(q.queued, strings(want.get("queued").unwrap()), "{at}");
            assert_eq!(q.order, strings(want.get("order").unwrap()), "{at}");
            assert_eq!(q.context, strings(want.get("context").unwrap()), "{at}");
            assert_eq!(q.library.iter().map(|x| x.path.clone()).collect::<Vec<_>>(), strings(want.get("library").unwrap()), "{at}");
            assert_eq!(q.pos as i64, want.get("pos").unwrap().as_i64().unwrap(), "{at}");
            assert_eq!(q.top as i64, want.get("top").unwrap().as_i64().unwrap(), "{at}");
            let mut inserted: Vec<i64> = q.inserted.iter().map(|i| *i as i64).collect();
            inserted.sort_unstable();
            let want_ins: Vec<i64> = arr(want, "inserted").iter().map(|x| x.as_i64().unwrap()).collect();
            assert_eq!(inserted, want_ins, "{at}");
            let mut disliked: Vec<String> = q.disliked.iter().cloned().collect();
            disliked.sort();
            assert_eq!(disliked, strings(want.get("disliked").unwrap()), "{at}");
        }
    }
}

#[test]
fn a_deleted_songs_like_label_and_last_song_go_as_in_python() {
    let v = load();
    let style = json::Style { indent: None, compact: false, ensure_ascii: false, sort_keys: true };
    for case in arr(&v, "forgets") {
        let mut st = PlayerState::from_json(v.get("state").unwrap());
        let path = case.get("path").unwrap().as_str().unwrap();
        assert_eq!(st.forget_song(path), case.get("changed").unwrap().as_bool().unwrap(), "{path}");
        assert_eq!(json::dumps(&st.to_json(), style), json::dumps(case.get("out").unwrap(), style), "{path}");
    }
}
