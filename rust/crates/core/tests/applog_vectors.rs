//! The error log (2.6, item 12) against Python's answers
//! (`rust/tools/gen_applog_vectors.py` → `python_applog.json`), so both apps write and
//! read the same files: hidden secrets, cleaned texts and sources, whole entries,
//! parsed files, day file names, which files are removed, the level filter, the start
//! entry and Copy Diagnostic Information.

use chrono::NaiveDate;
use realhires::applog::{self, Entry};
use realhires::json::{self, Value};
use sha1::{Digest, Sha1};

fn load() -> Value {
    let path = format!("{}/tests/python_applog.json", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_array().unwrap()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_str().unwrap()
}

fn int(v: &Value, key: &str) -> i64 {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_i64().unwrap()
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    arr(v, key).iter().map(|s| s.as_str().unwrap().to_string()).collect()
}

fn sha1_hex(s: &str) -> String {
    Sha1::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn day(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

fn entry(v: &Value) -> Entry {
    Entry {
        time: text(v, "time").into(),
        level: text(v, "level").into(),
        source: text(v, "source").into(),
        message: text(v, "message").into(),
    }
}

/// The texts the long cases were made of (as in the generator).
fn long_text(kind: i64) -> String {
    match kind {
        0 => "x".repeat(70000),
        1 => "abc\n".repeat(20000) + "token=end",
        2 => "é".repeat(65537),
        _ => "y".repeat(65536),
    }
}

#[test]
fn constants_are_pythons() {
    let c = load().get("constants").unwrap().clone();
    assert_eq!(int(&c, "keep_days"), applog::KEEP_DAYS);
    assert_eq!(int(&c, "max_total_bytes") as u64, applog::MAX_TOTAL_BYTES);
    assert_eq!(text(&c, "hidden"), applog::HIDDEN);
    assert_eq!(strings(&c, "levels"), applog::LEVELS);
    assert_eq!(strings(&c, "filters"), applog::FILTERS);
    assert_eq!(text(&c, "cont"), applog::CONT);
    assert_eq!(int(&c, "max_entry_chars") as usize, applog::MAX_ENTRY_CHARS);
    assert_eq!(int(&c, "head_chars") as usize, applog::HEAD_CHARS);
    assert_eq!(int(&c, "max_source") as usize, applog::MAX_SOURCE);
    assert_eq!(int(&c, "max_shown") as usize, applog::MAX_SHOWN);
    assert_eq!(int(&c, "diagnostic_errors") as usize, applog::DIAGNOSTIC_ERRORS);
    assert_eq!(text(&c, "logs_env"), applog::LOGS_ENV);
    let mut headers: Vec<&str> = applog::HEADER_NAMES.to_vec();
    headers.sort();
    assert_eq!(strings(&c, "header_names"), headers);
    let mut secrets: Vec<&str> = applog::SECRET_NAMES.to_vec();
    secrets.sort();
    assert_eq!(strings(&c, "secret_names"), secrets);
}

#[test]
fn secrets_are_hidden_as_python_hides_them() {
    let v = load();
    for case in arr(&v, "redact") {
        assert_eq!(applog::redact(text(case, "text")), text(case, "out"), "{case:?}");
    }
    for case in arr(&v, "clean") {
        assert_eq!(applog::clean_message(text(case, "text")), text(case, "out"), "{case:?}");
    }
    for case in arr(&v, "long") {
        let t = long_text(int(case, "kind"));
        assert_eq!(sha1_hex(&t), text(case, "text_sha1"));
        let out = applog::clean_message(&t);
        assert_eq!(out.chars().count() as i64, int(case, "out_len"));
        assert_eq!(sha1_hex(&out), text(case, "out_sha1"), "{}", int(case, "kind"));
    }
    for case in arr(&v, "sources") {
        assert_eq!(applog::clean_source(text(case, "source")), text(case, "out"), "{case:?}");
    }
}

#[test]
fn entries_are_written_and_read_as_python_does() {
    let v = load();
    for case in arr(&v, "format") {
        let got = applog::format_entry(text(case, "time"), text(case, "level"), text(case, "source"), text(case, "message"));
        assert_eq!(got, text(case, "out"), "{case:?}");
    }
    for case in arr(&v, "parse") {
        let got = applog::parse(text(case, "text"));
        let want = arr(case, "entries");
        assert_eq!(got.len(), want.len(), "{case:?}");
        for (g, w) in got.iter().zip(want) {
            assert_eq!(*g, entry(w), "{case:?}");
            assert_eq!(g.text(), text(w, "text"));
        }
    }
    for case in arr(&v, "stamps") {
        let p: Vec<i64> = arr(case, "parts").iter().map(|x| x.as_i64().unwrap()).collect();
        let when = NaiveDate::from_ymd_opt(p[0] as i32, p[1] as u32, p[2] as u32)
            .unwrap()
            .and_hms_micro_opt(p[3] as u32, p[4] as u32, p[5] as u32, p[6] as u32)
            .unwrap();
        assert_eq!(applog::stamp(&when), text(case, "out"));
    }
}

#[test]
fn day_files_and_what_is_removed_are_pythons() {
    let v = load();
    for case in arr(&v, "days") {
        let want = case.get("day").unwrap().as_str().map(day);
        assert_eq!(applog::day_of(text(case, "name")), want, "{case:?}");
    }
    for case in arr(&v, "file_names") {
        assert_eq!(applog::file_name(day(text(case, "day"))), text(case, "name"));
    }
    for case in arr(&v, "remove") {
        let files: Vec<(String, u64)> = arr(case, "files")
            .iter()
            .map(|f| {
                let f = f.as_array().unwrap();
                (f[0].as_str().unwrap().to_string(), f[1].as_i64().unwrap() as u64)
            })
            .collect();
        assert_eq!(applog::to_remove(&files, day(text(case, "today"))), strings(case, "out"), "{case:?}");
    }
}

#[test]
fn the_filter_the_start_and_the_diagnostics_are_pythons() {
    let v = load();
    let entries = applog::parse(
        "2026-12-02 10:00:00.000 INFO    app: started\n2026-12-02 10:00:01.000 WARNING lyrics: busy\n\
         2026-12-02 10:00:02.000 ERROR   playback: failed\n    FFmpeg said so\n",
    );
    for case in arr(&v, "shown") {
        let got = applog::shown(&entries, text(case, "choice"));
        let levels: Vec<String> = got.iter().map(|e| e.level.clone()).collect();
        assert_eq!(levels, strings(case, "levels"), "{case:?}");
        assert_eq!(applog::entries_text(&got), text(case, "text"));
    }
    for case in arr(&v, "startup") {
        let device = case.get("device").unwrap().as_str();
        let got = applog::startup_text(text(case, "app"), text(case, "system"), text(case, "ffmpeg"), device);
        assert_eq!(got, text(case, "out"), "{case:?}");
    }
    for case in arr(&v, "diagnostics") {
        let errors: Vec<Entry> = arr(case, "errors").iter().map(entry).collect();
        let got = applog::diagnostics(
            text(case, "app"),
            text(case, "system"),
            text(case, "ffmpeg"),
            case.get("device").unwrap().as_str(),
            text(case, "folder"),
            &errors,
        );
        assert_eq!(got, text(case, "out"), "{case:?}");
    }
    let a = v.get("app_line").unwrap();
    assert_eq!(applog::app_line(text(a, "version"), text(a, "flavour")), text(a, "out"));
    for case in arr(&v, "os_release") {
        assert_eq!(applog::os_release(text(case, "text")), text(case, "out"), "{case:?}");
    }
}

#[test]
fn the_entry_a_playback_error_opens_is_pythons() {
    let v = load();
    let cases = arr(&v, "find");
    assert!(cases.len() >= 5);
    for case in cases {
        let entries: Vec<Entry> = arr(case, "entries").iter().map(entry).collect();
        let want = case.get("out").unwrap().as_i64().map(|i| i as usize);
        assert_eq!(applog::find_entry(&entries, text(case, "time"), text(case, "source")), want, "{case:?}");
    }
}
