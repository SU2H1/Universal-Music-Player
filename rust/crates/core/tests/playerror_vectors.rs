//! A playback error in a sentence (2.6, item 1z) against Python's answers
//! (`rust/tools/gen_playerror_vectors.py` → `python_playerror.json`): the kinds, the
//! sentences, the markers, the kind of every FFmpeg and sound-output text, and the log
//! entry's text.

use realhires::json::{self, Value};
use realhires::playerror as pe;

fn load() -> Value {
    let path = format!("{}/tests/python_playerror.json", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_array().unwrap()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_str().unwrap()
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    arr(v, key).iter().map(|s| s.as_str().unwrap().to_string()).collect()
}

#[test]
fn kinds_sentences_and_markers_are_pythons() {
    let v = load();
    assert_eq!(strings(&v, "kinds"), pe::KINDS);
    assert_eq!(strings(&v, "sentences"), pe::SENTENCES);
    assert_eq!(strings(&v, "stages"), pe::STAGES);
    let m = v.get("markers").unwrap();
    assert_eq!(strings(m, "missing"), pe::MISSING_MARKERS);
    assert_eq!(strings(m, "locked"), pe::LOCKED_MARKERS);
    assert_eq!(strings(m, "damaged_first"), pe::DAMAGED_FIRST);
    assert_eq!(strings(m, "unsupported"), pe::UNSUPPORTED_MARKERS);
    assert_eq!(strings(m, "damaged"), pe::DAMAGED_MARKERS);
    assert_eq!(strings(m, "no_output"), pe::NO_OUTPUT_MARKERS);
    assert_eq!(strings(&v, "causes"), pe::CAUSES);
    for case in arr(&v, "sentence") {
        assert_eq!(pe::sentence(text(case, "kind")), text(case, "out"), "{case:?}");
        assert_eq!(pe::cause(text(case, "kind")), text(case, "cause"), "{case:?}");
    }
    for case in arr(&v, "cause_of") {
        assert_eq!(pe::cause_of(text(case, "message")), text(case, "out"), "{case:?}");
    }
}

#[test]
fn every_text_gets_pythons_kind() {
    let v = load();
    let cases = arr(&v, "classify");
    assert!(cases.len() > 80);
    for case in cases {
        let exists = case.get("exists").unwrap().as_bool().unwrap();
        let got = pe::classify(text(case, "text"), exists, text(case, "stage"));
        assert_eq!(got, text(case, "kind"), "{case:?}");
    }
}

#[test]
fn the_log_entry_is_pythons() {
    let v = load();
    for case in arr(&v, "log_text") {
        let got = pe::log_text(text(case, "path"), text(case, "kind"), text(case, "output"), text(case, "stage"));
        assert_eq!(got, text(case, "out"), "{case:?}");
    }
}
