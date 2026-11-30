//! The VST host (2.5, item 11c) against Python's answers (`rust/tools/gen_vst_vectors.py` →
//! `python_vsthost.json`): the file and processor checks, the state of `dsp.vst`, the texts,
//! and, with the test plugins of `tests/vst/gain.c` built here by the C compiler on the PATH
//! (skipped without one), the checks of every plugin, the samples the gain plugin gives for
//! the same input as Python's host gave, the host's answers, the check in a process of its
//! own (the crashing and the hanging plugin) and the rack (parameters, chunks, files checked
//! again, the load guard).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use realhires::dspchain as d;
use realhires::json::{self, Value};
use realhires::vsthost::{self as v, Rack};

fn load() -> Value {
    let path = format!("{}/tests/python_vsthost.json", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn arr<'a>(x: &'a Value, key: &str) -> &'a Vec<Value> {
    x.get(key).unwrap_or_else(|| panic!("no {key}")).as_array().unwrap()
}

fn text<'a>(x: &'a Value, key: &str) -> &'a str {
    x.get(key).unwrap_or_else(|| panic!("no {key}")).as_str().unwrap()
}

/// JSON values equal as Python compares them (numbers by value, NaN equal to NaN).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Int(x), Value::Float(y)) | (Value::Float(y), Value::Int(x)) => *x as f64 == *y,
        (Value::Float(x), Value::Float(y)) => x == y || (x.is_nan() && y.is_nan()),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, val)| y.iter().any(|(k2, v2)| k == k2 && same(val, v2)))
        }
        _ => a == b,
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn file_checks_state_and_texts_are_pythons() {
    let data = load();
    for case in arr(&data, "check_binary") {
        let head = hex(text(case, "head"));
        let (sys, mach) = (text(case, "system"), text(case, "machine"));
        assert_eq!(v::check_binary(&head, sys, mach), text(case, "why"), "{}", text(case, "head"));
        let (kind, cpus) = v::binary_kind(&head);
        let want = case.get("kind").unwrap().as_array().unwrap();
        assert_eq!(kind, want[0].as_str(), "{}", text(case, "head"));
        let want_cpus: Vec<&str> = want[1].as_array().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
        assert_eq!(cpus, want_cpus);
    }
    for case in arr(&data, "check_name") {
        assert_eq!(v::check_name(text(case, "path"), text(case, "system")), text(case, "why"), "{}", text(case, "path"));
    }
    for case in arr(&data, "clean") {
        let got: Value = match case.get("state") {
            Some(state) => d::clean_state(Some(state)).to_json(),
            None => Value::Array(d::clean_vst(case.get("in")).iter().map(|e| e.to_json()).collect()),
        };
        assert!(same(&got, case.get("out").unwrap()), "{}\n got  {}", json::dumps(case, json::Style::DEFAULT), json::dumps(&got, json::Style::DEFAULT));
    }
    let t = data.get("texts").unwrap();
    assert_eq!(v::vendor_version() as i64, t.get("vendor_version").unwrap().as_i64().unwrap());
    assert_eq!(v::not_found("Gain.so"), text(t, "not_found"));
    assert_eq!(v::channels(1, 1), text(t, "channels"));
    assert_eq!(v::hung(30), text(t, "hung"));
    assert_eq!(v::on_text(&["Test Gain".into(), "Reverb".into()]), text(t, "on_text"));
    assert_eq!(v::on_text(&[]), text(t, "on_none"));
    assert_eq!(v::broken_params(200_000), text(t, "broken"));
    let shown = t.get("shown").unwrap().as_array().unwrap();
    let entry = |path: &str, name: &str| d::VstEntry { path: path.into(), name: name.into(), ..Default::default() };
    assert_eq!(v::shown_name(&entry("/x/My Reverb.so", "")), shown[0].as_str().unwrap());
    assert_eq!(v::shown_name(&entry("/x/a.so", "A")), shown[1].as_str().unwrap());
    let fixed: Vec<&str> = t.get("fixed").unwrap().as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
    assert_eq!(fixed, v::FIXED_MESSAGES.to_vec());
    // base64 both ways
    for s in ["", "R05DMQ==", "QUJD", "QUI=", "QQ==", "x", "QUJD=", "Q===", "!!!!"] {
        let decoded = v::decode_chunk(Some(s));
        if let Some(b) = &decoded {
            assert_eq!(v::encode_chunk(Some(b)).as_deref(), Some(s));
        }
        assert_eq!(decoded.is_some(), ["R05DMQ==", "QUJD", "QUI=", "QQ=="].contains(&s), "{s}");
    }
}

// ------------------------------------------------------------- the plugins ---
fn suffix() -> &'static str {
    if cfg!(windows) {
        ".dll"
    } else if cfg!(target_os = "macos") {
        ".dylib"
    } else {
        ".so"
    }
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for ext in ["", ".exe"] {
            let p = dir.join(format!("{name}{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

const KINDS: [(&str, u32); 9] = [
    ("gain", 0), ("synth", 1), ("mono", 2), ("crash", 3), ("hang", 4), ("noreplacing", 5), ("noentry", 6),
    ("badmagic", 7), ("nan", 8),
];

/// The test plugins built into `dir` (None: no C compiler on the PATH), as tests/vst_plugins.py builds them.
fn build(dir: &Path) -> Option<Vec<(String, String)>> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/vst/gain.c");
    let cc = ["cc", "gcc", "clang"].iter().find_map(|n| which(n)).map(|p| p.to_string_lossy().into_owned());
    let cl = if cc.is_none() && cfg!(windows) { which("cl").map(|_| "cl".to_string()) } else { None };
    if cc.is_none() && cl.is_none() {
        eprintln!("skipped: no C compiler (cc, gcc, clang or cl) on the PATH to build the test VST plugins");
        return None;
    }
    std::fs::create_dir_all(dir).unwrap();
    let mut out = vec![];
    for (kind, n) in KINDS {
        let file = dir.join(format!("{kind}{}", suffix()));
        if !file.exists() {
            let mut cmd = match (&cc, &cl) {
                (_, Some(_)) => {
                    let mut c = Command::new("cl");
                    c.args(["/nologo", "/LD", "/O2", &format!("/DKIND={n}")]).arg(&source).arg(format!("/Fe{}", file.display()));
                    c.arg(format!("/Fo{}", dir.join(format!("{kind}.obj")).display()));
                    c
                }
                (Some(cc), None) => {
                    let mut c = Command::new(cc);
                    if cfg!(target_os = "macos") {
                        c.arg("-dynamiclib");
                    } else if cfg!(windows) {
                        c.arg("-shared");
                    } else {
                        c.args(["-shared", "-fPIC"]);
                    }
                    c.args(["-O2", &format!("-DKIND={n}"), "-o"]).arg(&file).arg(&source);
                    if !cfg!(windows) && !cfg!(target_os = "macos") {
                        c.arg("-lm");
                    }
                    c
                }
                _ => unreachable!(),
            };
            let st = cmd.current_dir(dir).output().unwrap();
            assert!(st.status.success(), "{}", String::from_utf8_lossy(&st.stderr));
        }
        out.push((kind.to_string(), file.to_string_lossy().into_owned()));
    }
    Some(out)
}

fn plugins(name: &str) -> Option<std::collections::HashMap<String, String>> {
    let dir = std::env::temp_dir().join(format!("rhr-vst-{name}-{}", std::process::id()));
    build(&dir).map(|v| v.into_iter().collect())
}

/// The child of `probe()` in these tests: this test binary, running only `probe_child`.
fn child_command(plugin: &str, answer: &str) -> Command {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "probe_child", "--nocapture", "--test-threads=1", "-q"]);
    c.env("REALHIRES_VST_PROBE_CHILD", format!("{plugin}\n{answer}"));
    c
}

#[test]
fn probe_child() {
    // (does nothing unless a test started this binary as a check's process)
    if let Ok(args) = std::env::var("REALHIRES_VST_PROBE_CHILD") {
        let args: Vec<String> = args.split('\n').map(str::to_string).collect();
        v::probe_main(&args);
    }
}

#[test]
fn every_plugin_is_checked_and_the_gain_plugin_gives_pythons_samples() {
    let Some(p) = plugins("vectors") else { return };
    let data = load();
    let probes = data.get("probes").unwrap();
    for (kind, path) in &p {
        let Some(want) = probes.get(kind) else { continue };
        let got = v::probe_json(path);
        assert!(same(&got, want), "{kind}:\n got  {}\n want {}", json::dumps(&got, json::Style::DEFAULT), json::dumps(want, json::Style::DEFAULT));
    }
    // the same samples as Python's host, for the same input and values
    let input: Vec<f32> = arr(&data, "input").iter().map(|x| x.as_f64().unwrap() as f32).collect();
    let mut plugin = v::Plugin::load(&p["gain"], 48000.0).unwrap();
    for (case, shown) in arr(&data, "process").iter().zip(arr(&data, "params")) {
        let (value, polarity) = (case.get("value").unwrap().as_f64().unwrap(), case.get("polarity").unwrap().as_f64().unwrap());
        plugin.set_param(0, value);
        plugin.set_param(1, polarity);
        let params = Value::Array(vec![plugin.param(0).to_json(), plugin.param(1).to_json()]);
        assert!(same(&params, shown.get("params").unwrap()), "{}", json::dumps(&params, json::Style::DEFAULT));
        let mut x = input.clone();
        plugin.process(&mut x);
        let want: Vec<f64> = arr(case, "output").iter().map(|y| y.as_f64().unwrap()).collect();
        assert_eq!(x.len(), want.len());
        for (i, (a, b)) in x.iter().zip(&want).enumerate() {
            // (another libm may round pow() differently in the last digit)
            assert!((*a as f64 - b).abs() <= 1e-6 * b.abs().max(1e-3), "sample {i}: {a} != {b} (value {value})");
        }
    }
    assert_eq!(v::encode_chunk(plugin.get_chunk().as_deref()).as_deref(), data.get("chunk").unwrap().as_str());
    // what the host told the plugin
    let told = v::program_name(&plugin);
    for part in ["version=2400", "rate=48000", "block=512", "level=1", "process_level=2", "vendor=SU2H1",
                 "product=Universal Music Player", "language=1", "set_rate=48000", "set_block=512", "mains=1"] {
        assert!(told.contains(part), "{part} in {told}");
    }
    assert!(told.contains(&format!("vendor_version={}", v::vendor_version())), "{told}");
    plugin.set_rate(96000.0);
    let told = v::program_name(&plugin);
    assert!(told.contains("set_rate=96000") && told.contains(" rate=96000") && told.contains("mains=1"), "{told}");
    plugin.close();
}

#[test]
fn the_check_in_a_process_of_its_own_survives_crashing_and_hanging_plugins() {
    let Some(p) = plugins("probe") else { return };
    let info = v::probe(&p["gain"], child_command, Duration::from_secs(60)).unwrap();
    assert_eq!((info.name.as_str(), info.inputs, info.outputs, info.chunk), ("Test Gain", 2, 2, true));
    assert_eq!(v::probe(&p["crash"], child_command, Duration::from_secs(60)).unwrap_err(), v::CRASHED);
    assert_eq!(v::probe(&p["synth"], child_command, Duration::from_secs(60)).unwrap_err(), v::INSTRUMENT);
    assert_eq!(v::probe(&p["hang"], child_command, Duration::from_secs(2)).unwrap_err(), v::hung(2));
    let gone = std::env::temp_dir().join(format!("nothing-here{}", suffix()));
    assert_eq!(v::probe(&gone.to_string_lossy(), child_command, Duration::from_secs(5)).unwrap_err(), v::not_found(&format!("nothing-here{}", suffix())));
}

#[test]
fn the_rack_keeps_values_and_chunks_and_checks_changed_files_again() {
    let Some(p) = plugins("rack") else { return };
    let dir = std::env::temp_dir().join(format!("rhr-vst-rack-copy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("gain{}", suffix())).to_string_lossy().into_owned();
    std::fs::copy(&p["gain"], &path).unwrap();
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = asked.clone();
    let rack = Rack::new(Box::new(move |path: &str| {
        log.lock().unwrap().push(path.to_string());
        v::probe(path, child_command, Duration::from_secs(60))
    }));
    let info = v::probe_here(&path).unwrap();
    assert_eq!(rack.add(&path, &info), Ok(0));
    assert_eq!(rack.set_param(0, 0, 0.25).unwrap().display, "-15.0");
    rack.set_param(0, 1, 1.0);
    let entries = rack.entries();
    assert_eq!(entries[0].params, vec![0.25, 1.0]);
    assert_eq!(entries[0].stamp, v::stamp(&path));
    let mut chunk = b"GNC1".to_vec();
    chunk.extend(0.25f32.to_le_bytes());
    chunk.extend(1.0f32.to_le_bytes());
    assert_eq!(v::decode_chunk(entries[0].chunk.as_deref()), Some(chunk));
    // as Python wrote it, and back
    let raw = Value::Array(entries.iter().map(|e| e.to_json()).collect());
    assert_eq!(d::clean_vst(Some(&raw)), entries);
    rack.close();
    let again = Rack::new(Box::new(|_: &str| Err("no".into())));
    again.load(&entries, true);
    assert_eq!(v::with_plugin(&again, 0, |pl| pl.params()), Some(vec![0.25, 1.0]));
    let only_chunk = vec![d::VstEntry { params: vec![], ..entries[0].clone() }];
    again.load(&only_chunk, true);
    assert_eq!(v::with_plugin(&again, 0, |pl| pl.params()), Some(vec![0.25, 1.0]));
    again.reset(0);
    assert_eq!(v::with_plugin(&again, 0, |pl| pl.params()), Some(vec![(2.0f32 / 3.0) as f64, 0.0]));
    // a changed file is checked again first (here: the check says no)
    let changed = vec![d::VstEntry { stamp: vec![1, 2], ..entries[0].clone() }];
    again.load(&changed, true);
    assert!(!again.views()[0].loaded && again.views()[0].error == "no");
    rack.load(&changed, true);
    assert_eq!(asked.lock().unwrap().clone(), vec![path.clone()]);
    assert!(rack.views()[0].loaded && rack.views()[0].entry.stamp == v::stamp(&path));
    // the samples: through the plugins that are on, in order
    let mut x = vec![0.5f32, -0.25, 0.125, 1.0];
    rack.process(&mut x, 44100.0);
    let g = 10f64.powf((-24.0 + 36.0 * 0.25f32 as f64) / 20.0) as f32;
    assert_eq!(x, vec![-0.5 * g, 0.25 * g, -0.125 * g, -g]);
    rack.set_on(0, false);
    let mut y = vec![0.5f32, -0.25];
    rack.process(&mut y, 44100.0);
    assert_eq!(y, vec![0.5, -0.25]);
    // after a start that crashed loading them, none is loaded until it is switched on
    again.load(&entries, false);
    assert!(again.views()[0].waiting && !again.active());
    again.set_on(0, true);
    assert!(again.active());
    let guard = v::LoadGuard::new(&dir);
    guard.during(|| assert!(guard.crashed_before()));
    assert!(!guard.crashed_before());
    // a plugin file that is gone
    std::fs::remove_file(&path).unwrap();
    again.load(&entries, true);
    assert!(again.views()[0].missing && again.views()[0].error.contains("could not be found"));
}
