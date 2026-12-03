//! The Quality column's tooltip and sort, renaming a genre, composer or year,
//! and the EQ preset match, against Python's answers
//! (`rust/tools/gen_player_vectors.py` → `python_library.json`).

use realhires::eq::EqState;
use realhires::json::{self, Value};
use realhires::musiclib::{self, Track};
use realhires::playerstate::{EqPreset, PlayerState};
use realhires::tagedit;

fn load(name: &str) -> Value {
    let path = format!("{}/tests/{name}", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn pairs(v: &Value) -> Vec<(String, String)> {
    match v {
        Value::Object(o) => o.iter().map(|(k, x)| (k.clone(), text(x))).collect(),
        _ => vec![],
    }
}

#[test]
fn quality_column_matches_python() {
    let data = load("python_library.json");
    for case in data.get("quality").unwrap().as_array().unwrap() {
        let t = Track::from_json(case.get("track").unwrap()).unwrap();
        assert_eq!(musiclib::quality(&t), text(case.get("quality").unwrap()), "{}", t.path);
        assert_eq!(musiclib::quality_detail(&t), text(case.get("detail").unwrap()), "{}", t.path);
        let sort = case.get("sort").unwrap().as_array().unwrap();
        let (bits, rate, float, kbps) = musiclib::quality_sort(&t);
        assert_eq!(
            (bits, rate, float, kbps),
            (sort[0].as_i64().unwrap(), sort[1].as_i64().unwrap(), sort[2].as_bool().unwrap(), sort[3].as_i64().unwrap()),
            "{}",
            t.path
        );
    }
}

#[test]
fn renaming_groups_matches_python() {
    let data = load("python_library.json");
    for d in data.get("dates").unwrap().as_array().unwrap() {
        let d = d.as_array().unwrap();
        assert_eq!(tagedit::renamed_date(&text(&d[0]), &text(&d[1])), text(&d[2]), "{:?}", d[0]);
    }
    for c in data.get("group_names").unwrap().as_array().unwrap() {
        let got = tagedit::check_group_name(&text(c.get("kind").unwrap()), &text(c.get("name").unwrap()));
        match (c.get("ok"), got) {
            (Some(ok), Ok(n)) => assert_eq!(n, text(ok)),
            (None, Err(e)) => assert_eq!(e.0, text(c.get("error").unwrap())),
            (want, got) => panic!("{:?}: wanted {want:?}, got {got:?}", c.get("name")),
        }
    }
    for c in data.get("group_changes").unwrap().as_array().unwrap() {
        let got = tagedit::group_changes(&text(c.get("kind").unwrap()), &text(c.get("name").unwrap()), &pairs(c.get("tags").unwrap()));
        assert_eq!(got, pairs(c.get("changes").unwrap()));
    }
}

#[test]
fn preset_match_ignores_the_on_switch_as_in_python() {
    let data = load("python_library.json");
    let mut st = PlayerState::default();
    for p in data.get("presets").unwrap().as_array().unwrap() {
        st.eq_presets.push(EqPreset { name: text(p.get("name").unwrap()), eq: EqState::from_json(p.get("eq").unwrap()) });
    }
    for m in data.get("matches").unwrap().as_array().unwrap() {
        st.eq = EqState::from_json(m.get("eq").unwrap());
        assert_eq!(st.matching_eq_preset(), text(m.get("match").unwrap()));
    }
}

/// 2.6 (1aa): the date a song came into the library (the migration rule and a new song's
/// date) and Recently Added's order, against Python's answers.
#[test]
fn date_added_and_recently_added_match_python() {
    let data = load("python_library.json");
    assert_eq!(data.get("library_version").unwrap().as_i64(), Some(musiclib::LIBRARY_VERSION));
    assert_eq!(data.get("reread_below").unwrap().as_i64(), Some(musiclib::REREAD_BELOW));
    let cases = data.get("date_added").unwrap().as_array().unwrap();
    assert!(cases.len() >= 18);
    for c in cases {
        let n = |k: &str| c.get(k).unwrap().as_i64().unwrap();
        let from_file = c.get("from_file").unwrap().as_bool().unwrap();
        assert_eq!(musiclib::date_added(n("created"), n("mtime"), n("now"), from_file), n("added"), "{c:?}");
    }
    let r = data.get("recently_added").unwrap();
    let tracks: Vec<Track> =
        r.get("tracks").unwrap().as_array().unwrap().iter().map(|t| Track::from_json(t).unwrap()).collect();
    let ints = |k: &str| -> Vec<i64> {
        r.get(k).unwrap().as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect()
    };
    let texts = |k: &str| -> Vec<String> { r.get(k).unwrap().as_array().unwrap().iter().map(text).collect() };
    assert_eq!(tracks.iter().map(musiclib::added_of).collect::<Vec<_>>(), ints("added_of"));
    let albums = musiclib::albums(&tracks);
    assert_eq!(albums.iter().map(|a| a.key.clone()).collect::<Vec<_>>(), texts("albums"));
    assert_eq!(albums.iter().map(musiclib::album_added).collect::<Vec<_>>(), ints("album_added"));
    let order: Vec<String> = musiclib::recently_added(&albums).into_iter().map(|i| albums[i].key.clone()).collect();
    assert_eq!(order, texts("recent"));
    // the index's `data` of a track carries the date added, the same text as Python's
    let style = json::Style { indent: None, compact: false, ensure_ascii: false, sort_keys: true };
    for (t, want) in tracks.iter().zip(texts("data")) {
        assert_eq!(json::dumps(&t.to_json(), style), want);
    }
}
