//! The DSP chain and its components (2.5) against Python's answers
//! (`rust/tools/gen_dspchain_vectors.py` → `python_dspchain.json`): the allowed filters,
//! the messages, the built-in components and the examples, every check of a component
//! file, parameter values, numbers, chains and their filter text, the player state, chain
//! presets and their files, the components folder (loading, importing), `ffmpeg -filters`
//! and the equalizer's FFmpeg filter.

use realhires::dspchain::{self as d, DspState, Val};
use realhires::eq::EqState;
use realhires::json::{self, Value};

fn load() -> Value {
    let path = format!("{}/tests/python_dspchain.json", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_array().unwrap()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_str().unwrap_or_else(|| panic!("{key} is no text"))
}

/// JSON values equal as Python compares them: objects without regard to the order of their
/// keys, numbers by value.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Int(x), Value::Float(y)) | (Value::Float(y), Value::Int(x)) => *x as f64 == *y,
        (Value::Float(x), Value::Float(y)) => x == y || (x.is_nan() && y.is_nan()),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.iter().any(|(k2, v2)| k == k2 && same(v, v2)))
        }
        _ => a == b,
    }
}

fn assert_same(got: &Value, want: &Value, what: &str) {
    assert!(
        same(got, want),
        "{what}:\n got  {}\n want {}",
        json::dumps(got, json::Style::DEFAULT),
        json::dumps(want, json::Style::DEFAULT)
    );
}

/// Two filter texts that differ at most in their numbers' last digits (1e-9).
fn close_texts(a: &str, b: &str) -> bool {
    let split = |s: &str| s.split([':', ',', '=']).map(str::to_string).collect::<Vec<_>>();
    let (x, y) = (split(a), split(b));
    x.len() == y.len()
        && x.iter().zip(&y).all(|(p, q)| {
            let (p, q) = (p.trim_end_matches("dB"), q.trim_end_matches("dB"));
            match (p.parse::<f64>(), q.parse::<f64>()) {
                (Ok(m), Ok(n)) => (m - n).abs() <= 1e-9 * m.abs().max(1.0),
                _ => p == q,
            }
        })
}

fn available(v: &Value) -> Option<Vec<String>> {
    v.as_array().map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect())
}

fn entries_json(e: &[d::Entry]) -> Value {
    Value::Array(e.iter().map(d::Entry::to_json).collect())
}

fn opt_text(v: Option<String>) -> Value {
    v.map(Value::Str).unwrap_or(Value::Null)
}

fn components(v: &Value) -> Vec<d::Component> {
    let mut comps = d::builtin().to_vec();
    for c in arr(v, "components") {
        comps.push(d::check_component(c, false).unwrap());
    }
    comps
}

#[test]
fn the_tables_and_the_messages_are_pythons() {
    let v = load();
    let allowed = v.get("allowed").unwrap().as_object().unwrap();
    let names: Vec<&str> = d::allowed_filters().iter().map(|f| f.name).collect();
    assert_eq!(names, allowed.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>());
    for f in d::allowed_filters() {
        let want = allowed.iter().find(|(k, _)| k == f.name).unwrap().1.clone();
        let options = Value::Object(f.options.iter().map(|(k, s)| (k.to_string(), s.to_json())).collect());
        let wo = want.get("options").unwrap().as_object().unwrap();
        assert_eq!(f.options.iter().map(|(k, _)| *k).collect::<Vec<_>>(), wo.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), "{}", f.name);
        assert_same(&options, want.get("options").unwrap(), f.name);
        assert_same(&Value::Array(f.fixed.iter().map(|s| Value::Str(s.to_string())).collect()), want.get("fixed").unwrap(), f.name);
        let ensure = Value::Array(
            f.ensure
                .iter()
                .map(|(n, t)| Value::Array(vec![Value::Array(n.iter().map(|x| Value::Str(x.to_string())).collect()), Value::Str(t.to_string())]))
                .collect(),
        );
        assert_same(&ensure, want.get("ensure").unwrap(), f.name);
    }
    let c = v.get("constants").unwrap();
    assert_eq!(text(c, "PREFIX"), d::PREFIX);
    assert_eq!(text(c, "TEMPLATE_CHARS"), d::TEMPLATE_CHARS);
    assert_eq!(text(c, "COMPONENT_FORMAT"), d::COMPONENT_FORMAT);
    assert_eq!(text(c, "CHAIN_FORMAT"), d::CHAIN_FORMAT);
    assert_eq!(text(c, "COMPONENTS_ENV"), d::COMPONENTS_ENV);
    assert_eq!(text(c, "FOLDER_NAME"), d::FOLDER_NAME);
    assert_eq!(text(c, "BUILTIN_PREFIX"), d::BUILTIN_PREFIX);
    for (key, n) in [
        ("MAX_CHAIN", d::MAX_CHAIN as f64),
        ("MAX_PRESETS", d::MAX_PRESETS as f64),
        ("MAX_FILE_BYTES", d::MAX_FILE_BYTES as f64),
        ("MAX_ID", d::MAX_ID as f64),
        ("MAX_NAME", d::MAX_NAME as f64),
        ("MAX_PRESET_NAME", d::MAX_PRESET_NAME as f64),
        ("MAX_AUTHOR", d::MAX_AUTHOR as f64),
        ("MAX_DESCRIPTION", d::MAX_DESCRIPTION as f64),
        ("MAX_HOMEPAGE", d::MAX_HOMEPAGE as f64),
        ("MAX_LABEL", d::MAX_LABEL as f64),
        ("MAX_UNIT", d::MAX_UNIT as f64),
        ("MAX_PARAMS", d::MAX_PARAMS as f64),
        ("MAX_CHOICES", d::MAX_CHOICES as f64),
        ("MAX_FILTERS", d::MAX_FILTERS as f64),
        ("MAX_FILTER_CHARS", d::MAX_FILTER_CHARS as f64),
        ("MAX_WORD", d::MAX_WORD as f64),
        ("MAX_NUMBER", d::MAX_NUMBER),
        ("NYQUIST_PART", d::NYQUIST_PART),
        ("GAIN_MAX", d::GAIN_MAX),
        ("PAN_GAIN_MAX", d::PAN_GAIN_MAX),
        ("ECHO_MAX_MS", d::ECHO_MAX_MS),
        ("COMPONENT_VERSION", d::COMPONENT_VERSION as f64),
        ("CHAIN_VERSION", d::CHAIN_VERSION as f64),
    ] {
        assert_eq!(c.get(key).unwrap().as_f64().unwrap(), n, "{key}");
    }
    let m = v.get("messages").unwrap();
    for (key, mine) in [
        ("NOT_A_COMPONENT", d::NOT_A_COMPONENT),
        ("UNKNOWN_VERSION", d::UNKNOWN_VERSION),
        ("NEWER_VERSION", d::NEWER_VERSION),
        ("BAD_TYPE", d::BAD_TYPE),
        ("BAD_ID", d::BAD_ID),
        ("RESERVED_ID", d::RESERVED_ID),
        ("NO_NAME", d::NO_NAME),
        ("BAD_HOMEPAGE", d::BAD_HOMEPAGE),
        ("PARAMS_NOT_A_LIST", d::PARAMS_NOT_A_LIST),
        ("TOO_MANY_PARAMS", d::TOO_MANY_PARAMS),
        ("NO_FILTER", d::NO_FILTER),
        ("FILTER_TOO_LONG", d::FILTER_TOO_LONG),
        ("TOO_MANY_FILTERS", d::TOO_MANY_FILTERS),
        ("EMPTY_FILTER", d::EMPTY_FILTER),
        ("BAD_PLACEHOLDER", d::BAD_PLACEHOLDER),
        ("BAD_PAN", d::BAD_PAN),
        ("TOO_LARGE", d::TOO_LARGE),
        ("UNREADABLE", d::UNREADABLE),
        ("IN_FOLDER", d::IN_FOLDER),
        ("NOT_A_CHAIN", d::NOT_A_CHAIN),
        ("CHAIN_UNKNOWN_VERSION", d::CHAIN_UNKNOWN_VERSION),
        ("CHAIN_NEWER_VERSION", d::CHAIN_NEWER_VERSION),
        ("CHAIN_NOT_A_LIST", d::CHAIN_NOT_A_LIST),
        ("CHAIN_TOO_LONG", d::CHAIN_TOO_LONG),
        ("NO_PRESET_NAME", d::NO_PRESET_NAME),
        ("TOO_MANY_PRESETS", d::TOO_MANY_PRESETS),
        ("CHAIN_TOO_LARGE", d::CHAIN_TOO_LARGE),
        ("DSP_ON", d::DSP_ON),
        ("REFUSED", d::REFUSED),
        ("OFF", d::OFF),
    ] {
        assert_eq!(text(m, key), mine, "{key}");
    }
}

#[test]
fn builtin_components_and_examples_are_pythons() {
    let v = load();
    let b = arr(&v, "builtin");
    assert_eq!(b.len(), d::builtin().len());
    for (want, c) in b.iter().zip(d::builtin()) {
        assert_same(&c.public_json(), want.get("component").unwrap(), &c.id);
        assert_eq!(d::component_text(c).unwrap(), text(want, "text"), "{}", c.id);
        for (rate, r) in want.get("render").unwrap().as_object().unwrap() {
            assert_eq!(d::render(c, &d::default_params(c), rate.parse().unwrap()), r.as_str().unwrap(), "{} at {rate}", c.id);
        }
    }
    for e in arr(&v, "examples") {
        let c = d::parse_component(text(e, "text")).unwrap();
        assert_same(&c.public_json(), e.get("component").unwrap(), text(e, "file"));
        for (rate, r) in e.get("render").unwrap().as_object().unwrap() {
            assert_eq!(d::render(&c, &d::default_params(&c), rate.parse().unwrap()), r.as_str().unwrap());
        }
    }
}

#[test]
fn every_check_of_a_component_file_says_what_python_says() {
    let v = load();
    let checks = arr(&v, "checks");
    assert!(checks.len() > 800);
    for case in checks {
        let data = case.get("data").unwrap();
        let got = d::check_component(data, false);
        match (case.get("error"), got) {
            (Some(err), Err(e)) => assert_eq!(e.0, err.as_str().unwrap(), "{}", json::dumps(data, json::Style::DEFAULT)),
            (None, Ok(c)) => {
                assert_same(&c.public_json(), case.get("ok").unwrap(), &json::dumps(data, json::Style::DEFAULT));
                assert_eq!(d::component_text(&c).unwrap(), text(case, "text"));
                let filters: Vec<String> = arr(case, "filters").iter().map(|x| x.as_str().unwrap().to_string()).collect();
                assert_eq!(d::filters_of(&c), filters);
            }
            (want, got) => panic!("{}: Python {:?}, Rust {:?}", json::dumps(data, json::Style::DEFAULT), want, got.map(|c| c.id)),
        }
    }
}

#[test]
fn values_and_numbers_are_pythons() {
    let v = load();
    let vals = v.get("values").unwrap();
    let c = d::check_component(vals.get("component").unwrap(), false).unwrap();
    assert_same(&d::params_json(&d::default_params(&c)), vals.get("defaults").unwrap(), "defaults");
    assert_same(&d::params_json(&d::clean_params_json(&c, Some(&Value::Str("nope".into())))), vals.get("not_a_dict").unwrap(), "not a dict");
    for case in arr(vals, "cases") {
        let given = case.get("params").unwrap();
        let clean = d::clean_params_json(&c, Some(given));
        assert_same(&d::params_json(&clean), case.get("clean").unwrap(), &json::dumps(given, json::Style::DEFAULT));
        for (rate, r) in case.get("render").unwrap().as_object().unwrap() {
            assert_eq!(d::render(&c, &clean, rate.parse().unwrap()), r.as_str().unwrap(), "{} at {rate}", json::dumps(given, json::Style::DEFAULT));
        }
    }
    for n in arr(&v, "numbers") {
        let x = n.get("value").unwrap().as_f64().unwrap();
        assert_eq!(d::fmt(x), text(n, "fmt"), "{x}");
        assert_eq!(d::q6(x), n.get("q6").unwrap().as_f64().unwrap(), "{x}");
    }
    assert_eq!(d::value_text(&Val::Word("tanh".into())), "tanh");
}

#[test]
fn chains_their_filter_text_and_the_player_state_are_pythons() {
    let v = load();
    let comps = components(&v);
    for case in arr(&v, "chains") {
        let chain = case.get("chain").unwrap();
        let have = available(case.get("available").unwrap());
        let have = have.as_deref();
        let what = json::dumps(case, json::Style::DEFAULT);
        assert_same(&entries_json(&d::clean_chain_json(chain, &comps)), case.get("clean").unwrap(), &what);
        let state = json::Obj::new().put("on", case.get("on").unwrap().clone()).put("chain", chain.clone()).build();
        assert_same(&entries_json(&d::clean_state(Some(&state)).chain), case.get("loose").unwrap(), &what);
        for (rate, f) in case.get("filter").unwrap().as_object().unwrap() {
            assert_same(&opt_text(d::ffmpeg_filter(chain, &comps, rate.parse().unwrap(), have)), f, &what);
        }
        let act = d::active_json(&state, &comps, have);
        match case.get("active").unwrap() {
            Value::Null => assert!(act.is_none(), "{what}"),
            want => {
                let act = act.as_ref().unwrap();
                for (rate, f) in want.as_object().unwrap() {
                    assert_same(&opt_text(act.filter(rate.parse().unwrap())), f, &what);
                }
            }
        }
        let n = act.as_ref().map(|a| a.len()).unwrap_or(0);
        assert_eq!(n as f64, case.get("count").unwrap().as_f64().unwrap(), "{what}");
        assert_eq!(d::summary_of(n), text(case, "summary"));
        // the state the app keeps gives the same
        let kept = d::clean_state(Some(&state));
        assert_eq!(d::count_active(&kept, &comps, have), n, "{what}");
    }
    for u in arr(&v, "unavailable") {
        let c = d::component(&comps, text(u, "id")).unwrap();
        assert_eq!(d::unavailable(c, available(u.get("available").unwrap()).as_deref()), text(u, "why"));
    }
    for s in arr(&v, "states") {
        let raw = s.get("raw").unwrap();
        assert_same(&d::clean_state(Some(raw)).to_json(), s.get("clean").unwrap(), &json::dumps(raw, json::Style::DEFAULT));
    }
    assert_eq!(d::clean_state(None), DspState::default());
}

#[test]
fn chain_presets_and_their_files_are_pythons() {
    let v = load();
    let comps = components(&v);
    let p = v.get("presets").unwrap();
    let mut st = DspState::default();
    for op in arr(p, "log") {
        let args = arr(op, "args");
        let name = args[0].as_str().unwrap();
        let replace = op.get("kw").unwrap().get("replace").and_then(|x| x.as_bool()).unwrap_or(false);
        let out: Value = match text(op, "op") {
            "save_preset" => {
                let chain = d::loose_chain(Some(&args[1]));
                match d::save_preset(&mut st, name, &chain, replace) {
                    Ok(n) => Value::Str(n),
                    Err(e) => json::Obj::new().put("error", e.0).build(),
                }
            }
            "check_preset_name" => {
                let renaming = op.get("kw").unwrap().get("renaming").and_then(|x| x.as_str()).unwrap_or("");
                match d::check_preset_name(&st, name, renaming) {
                    Ok(n) => Value::Str(n),
                    Err(e) => json::Obj::new().put("error", e.0).build(),
                }
            }
            "delete_preset" => {
                d::delete_preset(&mut st, name);
                Value::Null
            }
            other => panic!("{other}"),
        };
        assert_same(&out, op.get("out").unwrap(), &json::dumps(op, json::Style::DEFAULT));
        let names = Value::Array(st.presets.iter().map(|p| Value::Str(p.name.clone())).collect());
        assert_same(&names, op.get("names").unwrap(), "names");
    }
    assert_same(&st.to_json(), p.get("state").unwrap(), "state");
    for f in arr(&v, "chain_files") {
        match (d::chain_text(text(f, "name"), f.get("chain").unwrap()), f.get("error")) {
            (Ok(t), None) => assert_eq!(t, text(f, "text")),
            (Err(e), Some(err)) => assert_eq!(e.0, err.as_str().unwrap()),
            (got, want) => panic!("{got:?} {want:?}"),
        }
    }
    for f in arr(&v, "chain_parses") {
        match (d::parse_chain(text(f, "text"), text(f, "fallback")), f.get("error")) {
            (Ok((name, chain)), None) => {
                assert_eq!(name, text(f, "name"));
                assert_same(&entries_json(&chain), f.get("chain").unwrap(), text(f, "text"));
                assert_same(&entries_json(&d::clean_chain(&chain, &comps)), f.get("installed").unwrap(), text(f, "text"));
                let mut missing: Vec<String> = vec![];
                for e in &chain {
                    if d::component(&comps, &e.id).is_none() && !missing.contains(&e.id) {
                        missing.push(e.id.clone());
                    }
                }
                assert_same(&Value::Array(missing.into_iter().map(Value::Str).collect()), f.get("missing").unwrap(), "missing");
            }
            (Err(e), Some(err)) => assert_eq!(e.0, err.as_str().unwrap(), "{}", text(f, "text")),
            (got, want) => panic!("{}: {got:?} {want:?}", text(f, "text")),
        }
    }
}

#[test]
fn the_components_folder_is_read_and_filled_as_python_does() {
    let v = load();
    let files = v.get("files").unwrap();
    let tmp = std::env::temp_dir().join(format!("dspvec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let dir = tmp.join("components");
    std::fs::create_dir_all(&dir).unwrap();
    let listing = files.get("listing").unwrap();
    for (name, t) in listing.get("files").unwrap().as_object().unwrap() {
        std::fs::write(dir.join(name), t.as_str().unwrap()).unwrap();
    }
    let (loaded, skipped) = d::load_components(Some(&dir));
    let got = Value::Array(
        loaded
            .iter()
            .map(|c| {
                let file = c.file.as_deref().map(|f| std::path::Path::new(f).file_name().unwrap().to_string_lossy().into_owned()).unwrap_or_default();
                json::Obj::new().put("id", c.id.as_str()).put("name", c.name.as_str()).put("file", file).put("builtin", c.builtin).build()
            })
            .collect(),
    );
    assert_same(&got, listing.get("loaded").unwrap(), "loaded");
    let got = Value::Array(skipped.iter().map(|(n, w)| Value::Array(vec![Value::Str(n.clone()), Value::Str(w.clone())])).collect());
    assert_same(&got, listing.get("skipped").unwrap(), "skipped");
    let src = tmp.join("downloads");
    std::fs::create_dir_all(&src).unwrap();
    for (name, t) in files.get("sources").unwrap().as_object().unwrap() {
        std::fs::write(src.join(name), t.as_str().unwrap()).unwrap();
    }
    for want in arr(files, "imports") {
        let source = text(want, "source");
        match (d::import_component(&src.join(source), Some(&dir)), want.get("error")) {
            (Ok(c), None) => {
                let file = c.file.clone().unwrap();
                assert_eq!(c.id, text(want, "id"), "{source}");
                assert_eq!(c.name, text(want, "name"), "{source}");
                assert_eq!(std::path::Path::new(&file).file_name().unwrap().to_string_lossy(), text(want, "file"), "{source}");
                assert_eq!(std::fs::read_to_string(&file).unwrap(), text(want, "written"), "{source}");
            }
            (Err(e), Some(err)) => assert_eq!(e.0, err.as_str().unwrap(), "{source}"),
            (got, want) => panic!("{source}: {:?} {want:?}", got.map(|c| c.id)),
        }
    }
    let in_folder = d::import_component(&dir.join("z-dup.json"), Some(&dir)).err().map(|e| e.0).unwrap_or_default();
    assert_eq!(in_folder, text(files, "in_folder"));
    let after: Vec<Value> = d::load_components(Some(&dir))
        .0
        .iter()
        .filter(|c| !c.builtin)
        .map(|c| Value::Str(std::path::Path::new(c.file.as_ref().unwrap()).file_name().unwrap().to_string_lossy().into_owned()))
        .collect();
    assert_same(&Value::Array(after), files.get("after").unwrap(), "after");
    // removing a component deletes its file, never a built-in one
    let (now, _) = d::load_components(Some(&dir));
    let theirs = now.iter().find(|c| !c.builtin).unwrap();
    assert!(d::delete_component(theirs) && !std::path::Path::new(theirs.file.as_ref().unwrap()).exists());
    assert!(!d::delete_component(&d::builtin()[0]));
    let _ = std::fs::remove_dir_all(&tmp);
    for pair in arr(files, "file_names") {
        let p = pair.as_array().unwrap();
        assert_eq!(d::component_file_name(p[0].as_str().unwrap()), p[1].as_str().unwrap());
    }
    for case in arr(files, "unique_ids") {
        let c = case.as_array().unwrap();
        let taken: Vec<String> = c[1].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
        assert_eq!(d::unique_id(c[0].as_str().unwrap(), &taken), c[2].as_str().unwrap());
    }
    for case in arr(files, "unique_names") {
        let c = case.as_array().unwrap();
        let taken: Vec<String> = c[1].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
        assert_eq!(d::unique_name(c[0].as_str().unwrap(), &taken, d::MAX_NAME), c[2].as_str().unwrap());
    }
}

#[test]
fn ffmpeg_filters_the_equalizer_and_the_probe_are_pythons() {
    let v = load();
    let want: Vec<String> = arr(&v, "filters").iter().map(|x| x.as_str().unwrap().to_string()).collect();
    assert_eq!(d::parse_filters(text(&v, "filters_text")), want);
    for case in arr(&v, "eq_filters") {
        let st = EqState::from_json(case.get("state").unwrap());
        let rate = case.get("rate").unwrap().as_f64().unwrap();
        // the coefficients are Python's to the last digit; the pre-amp (the peak of the curve,
        // found by a search) agrees to about 1e-11 dB, as in `python_eq.json`
        let got = d::eq_filter(&st, rate);
        match case.get("filter").unwrap() {
            Value::Null => assert!(got.is_none()),
            want => assert!(close_texts(got.as_deref().unwrap(), want.as_str().unwrap()), "{got:?}\n{want:?}"),
        }
    }
    let args: Vec<Value> = d::probe_args("bass=g=3", 48000).into_iter().map(Value::Str).collect();
    assert_same(&Value::Array(args), v.get("probe_args").unwrap(), "probe_args");
}
