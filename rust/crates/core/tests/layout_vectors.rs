//! A layout of your own (2.5) against Python's answers (`rust/tools/gen_layout_vectors.py`
//! → `python_layout.json`): the tables and messages, cleaning messy layouts, which keys are
//! entries, the default lists, the merge rule, the shown entries, every change, the start
//! page, and layout files (the text written, and what reading texts gives, errors included).

use realhires::json::{self, Value};
use realhires::layout::{self, Layout, Part};

fn load() -> Value {
    let path = format!("{}/tests/python_layout.json", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_array().unwrap_or_else(|| panic!("{key} is not a list"))
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_str().unwrap()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
}

fn strs(v: &Value, key: &str) -> Vec<String> {
    strings(v.get(key).unwrap_or_else(|| panic!("no {key}")))
}

fn lay(v: &Value) -> Layout {
    Layout::from_json(v)
}

/// The Python layout as Rust's: every key, in Python's order, with the same values.
fn same_layout(rust: &Layout, python: &Value, at: &str) {
    let r = rust.to_json();
    let keys: Vec<&str> = python.as_object().unwrap_or_else(|| panic!("{at}: not a layout")).iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, layout::KEYS.to_vec(), "{at}: keys");
    assert_eq!(&r, python, "{at}");
}

fn pairs(list: &[(&str, &str)]) -> Value {
    Value::Object(list.iter().map(|(k, v)| (k.to_string(), Value::Str(v.to_string()))).collect())
}

#[test]
fn tables_and_messages_are_pythons() {
    let v = load();
    assert_eq!(text(&v, "format"), layout::FORMAT);
    assert_eq!(v.get("version").unwrap().as_i64(), Some(layout::VERSION));
    assert_eq!(v.get("max_file_bytes").unwrap().as_i64(), Some(layout::MAX_FILE_BYTES as i64));
    assert_eq!(v.get("max_entries").unwrap().as_i64(), Some(layout::MAX_ENTRIES as i64));
    assert_eq!(v.get("max_key").unwrap().as_i64(), Some(layout::MAX_KEY as i64));
    let w: Vec<i64> = arr(&v, "widths").iter().map(|x| x.as_i64().unwrap()).collect();
    assert_eq!(w, vec![layout::SIDEBAR_MIN_WIDTH, layout::SIDEBAR_WIDTH, layout::SIDEBAR_MAX_WIDTH]);
    assert_eq!(strs(&v, "sides"), layout::SIDES.to_vec());
    assert_eq!(strs(&v, "bar_places"), layout::BAR_PLACES.to_vec());
    assert_eq!(strs(&v, "cover_sides"), layout::COVER_SIDES.to_vec());
    assert_eq!(strs(&v, "row_sizes"), layout::ROW_SIZES.to_vec());
    assert_eq!(v.get("side_labels").unwrap(), &pairs(&layout::SIDE_LABELS));
    assert_eq!(v.get("bar_labels").unwrap(), &pairs(&layout::BAR_LABELS));
    assert_eq!(v.get("cover_labels").unwrap(), &pairs(&layout::COVER_LABELS));
    assert_eq!(v.get("row_labels").unwrap(), &pairs(&layout::ROW_LABELS));
    assert_eq!(text(&v, "start_last_label"), layout::START_LAST_LABEL);
    for (key, table) in [("sidebar", &layout::SIDEBAR[..]), ("foot", &layout::FOOT[..]), ("library", &layout::LIBRARY[..])] {
        let py: Vec<(String, String)> = arr(&v, key).iter().map(|e| (e.as_array().unwrap()[0].as_str().unwrap().into(), e.as_array().unwrap()[1].as_str().unwrap().into())).collect();
        let rs: Vec<(String, String)> = table.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        assert_eq!(py, rs, "{key}");
    }
    assert_eq!(strs(&v, "always"), layout::ALWAYS.to_vec());
    assert_eq!(strs(&v, "keys_order"), layout::KEYS.to_vec());
    assert_eq!(strs(&v, "messages"), layout::FIXED_MESSAGES.to_vec());
    same_layout(&Layout::default(), v.get("default").unwrap(), "default");
}

#[test]
fn messy_layouts_are_cleaned_as_python_cleans_them() {
    let v = load();
    for (i, c) in arr(&v, "clean").iter().enumerate() {
        let got = Layout::from_json(c.get("in").unwrap());
        same_layout(&got, c.get("out").unwrap(), &format!("clean {i}"));
        // cleaning again changes nothing
        assert_eq!(got.cleaned(), got, "clean {i} again");
    }
}

#[test]
fn keys_and_default_lists_are_pythons() {
    let v = load();
    for k in arr(&v, "keys") {
        let Some(key) = k.get("key").unwrap().as_str() else { continue };
        let flag = |name: &str| k.get(name).unwrap().as_bool().unwrap();
        assert_eq!(layout::sidebar_key(key), flag("sidebar"), "sidebar_key {key}");
        assert_eq!(layout::library_key(key), flag("library"), "library_key {key}");
        assert_eq!(layout::page_key(key), flag("page"), "page_key {key}");
        assert_eq!(layout::is_heading(key), flag("heading"), "is_heading {key}");
        assert_eq!(layout::entry_name(key), text(k, "name"), "entry_name {key}");
        assert_eq!(layout::clean_last(Some(&Value::Str(key.into()))), text(k, "last"), "clean_last {key}");
    }
    assert_eq!(layout::clean_last(Some(&Value::Int(3))), "");
    assert_eq!(layout::clean_last(None), "");
    for e in arr(&v, "entries") {
        let p = strs(e, "playlists");
        let t = strs(e, "tabs");
        assert_eq!(layout::sidebar_entries(&p, &t), strs(e, "sidebar"), "{p:?} {t:?}");
        assert_eq!(layout::library_entries(&t), strs(e, "library"), "{t:?}");
    }
}

#[test]
fn the_merge_rule_is_pythons() {
    let v = load();
    for (i, c) in arr(&v, "arrange").iter().enumerate() {
        let got = layout::arrange(&strs(c, "order"), &strs(c, "available"));
        assert_eq!(got, strs(c, "out"), "arrange {i}: {:?} over {:?}", strs(c, "order"), strs(c, "available"));
    }
}

#[test]
fn the_shown_entries_are_pythons() {
    let v = load();
    let av_side = strs(&v, "available_sidebar");
    let av_lib = strs(&v, "available_library");
    for (i, s) in arr(&v, "shown").iter().enumerate() {
        let l = lay(s.get("layout").unwrap());
        let rows = |key: &str| -> Vec<(String, bool)> {
            arr(s, key).iter().map(|r| (r.as_array().unwrap()[0].as_str().unwrap().into(), r.as_array().unwrap()[1].as_bool().unwrap())).collect()
        };
        assert_eq!(layout::rows(&l, Part::Sidebar, &av_side), rows("sidebar_rows"), "sidebar rows {i}");
        assert_eq!(layout::rows(&l, Part::Library, &av_lib), rows("library_rows"), "library rows {i}");
        assert_eq!(layout::shown_sidebar(&l, &av_side), strs(s, "sidebar"), "sidebar {i}");
        assert_eq!(layout::shown_foot(&l), strs(s, "foot"), "foot {i}");
        assert_eq!(layout::shown_library(&l, &av_lib), strs(s, "library"), "library {i}");
    }
}

#[test]
fn every_change_is_pythons() {
    let v = load();
    let av_side = strs(&v, "available_sidebar");
    let av_lib = strs(&v, "available_library");
    let base = lay(v.get("base").unwrap());
    let renamed = lay(v.get("renamed").unwrap());
    for (i, c) in arr(&v, "changes").iter().enumerate() {
        let op = text(c, "op");
        let part = c.get("part").and_then(Value::as_str).map(|p| Part::from_name(p).unwrap());
        let av = if part == Some(Part::Library) { &av_lib } else { &av_side };
        let n = || c.get("n").unwrap().as_i64().unwrap();
        let got = match op {
            "move" => layout::move_entry(&base, part.unwrap(), av, text(c, "key"), n()),
            "move_to" => layout::move_to(&base, part.unwrap(), av, text(c, "key"), n()),
            "set_shown" => layout::set_shown(&base, part.unwrap(), text(c, "key"), c.get("shown").unwrap().as_bool().unwrap()),
            "set_order" => layout::set_order(&base, part.unwrap(), &strs(c, "keys")),
            "set_value" => layout::set_value(&base, text(c, "name"), c.get("value").unwrap()).unwrap(),
            "rename_tab" => layout::rename_tab(&renamed, text(c, "old"), text(c, "new")),
            other => panic!("unknown op {other}"),
        };
        same_layout(&got, c.get("out").unwrap(), &format!("change {i} ({op})"));
    }
    assert!(layout::set_value(&base, "sidebar_order", &Value::Null).is_none());
}

#[test]
fn the_start_page_is_pythons() {
    let v = load();
    let av = strs(&v, "available_sidebar");
    let start = v.get("start").unwrap();
    assert_eq!(layout::start_choices(&av), strs(start, "choices"));
    for (i, c) in arr(start, "pages").iter().enumerate() {
        let l = lay(c.get("layout").unwrap());
        assert_eq!(layout::start_page(&l, text(c, "last"), &av), text(c, "out"), "start {i}: {:?} {}", l.start, text(c, "last"));
    }
}

#[test]
fn layout_files_are_pythons() {
    let v = load();
    for (i, t) in arr(&v, "texts").iter().enumerate() {
        let got = layout::parse_layout(text(t, "text"));
        match (got, t.get("error").unwrap()) {
            (Ok(l), Value::Null) => same_layout(&l, t.get("layout").unwrap(), &format!("text {i}")),
            (Err(e), Value::Str(want)) => assert_eq!(&e.0, want, "text {i}"),
            (got, want) => panic!("text {i}: {got:?}, Python: {want:?}"),
        }
    }
    for (i, w) in arr(&v, "written").iter().enumerate() {
        assert_eq!(layout::layout_text(&lay(w.get("layout").unwrap())), text(w, "text"), "written {i}");
    }
}
