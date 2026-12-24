//! ReplayGain, dither, resampling and the output format (2.5) against Python's answers
//! (`rust/tools/gen_audio_vectors.py` → `python_replaygain.json`, `python_dither.json`,
//! `python_audioout.json`).  The last tests use the `loudness` table of a library
//! database and measure a song with FFmpeg.

use realhires::audioout;
use realhires::bitperfect::{self, Access, Format, Mode, Song};
use realhires::dither::{self, Dither};
use realhires::json::{self, Value};
use realhires::musiclib::Track;
use realhires::replaygain::{self as rg, Known, LoudnessStore, Measured, Meter, TagGain};

fn load(name: &str) -> Value {
    let path = format!("{}/tests/{name}", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn arr<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_array().unwrap()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).unwrap_or_else(|| panic!("no {key}")).as_str().unwrap()
}

fn opt(v: &Value) -> Option<f64> {
    if v.is_null() {
        None
    } else {
        Some(v.as_f64().unwrap())
    }
}

fn close(a: Option<f64>, b: Option<f64>, what: &str) {
    match (a, b) {
        (None, None) => {}
        (Some(a), Some(b)) => {
            let tol = 1e-9 * a.abs().max(b.abs()).max(1e-3);
            assert!((a - b).abs() <= tol, "{what}: {a} != {b}");
        }
        _ => panic!("{what}: {a:?} != {b:?}"),
    }
}

fn pairs(v: &Value) -> Vec<(String, String)> {
    v.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect()
}

fn tag_gain(v: &Value) -> TagGain {
    let a = v.as_array().unwrap();
    TagGain { track_gain: opt(&a[0]), track_peak: opt(&a[1]), album_gain: opt(&a[2]), album_peak: opt(&a[3]) }
}

fn measured(v: &Value) -> Option<Measured> {
    if v.is_null() {
        return None;
    }
    let a = v.as_array().unwrap();
    Some(Measured { lufs: a[0].as_f64().unwrap(), peak_db: opt(&a[1]), duration: a[2].as_f64().unwrap() })
}

fn same_tags(got: &TagGain, want: &Value, what: &str) {
    let w = tag_gain(want);
    close(got.track_gain, w.track_gain, what);
    close(got.track_peak, w.track_peak, what);
    close(got.album_gain, w.album_gain, what);
    close(got.album_peak, w.album_peak, what);
}

// ------------------------------------------------------------------ replaygain ---

#[test]
fn replaygain_reads_tags_and_numbers_as_python_does() {
    let v = load("python_replaygain.json");
    for row in arr(&v, "numbers") {
        let r = row.as_array().unwrap();
        let t = r[0].as_str().unwrap();
        close(rg::parse_gain(t), opt(&r[1]), &format!("gain {t:?}"));
        close(rg::parse_peak(t), opt(&r[2]), &format!("peak {t:?}"));
        close(rg::parse_number(t), opt(&r[3]), &format!("number {t:?}"));
    }
    for row in arr(&v, "r128") {
        let r = row.as_array().unwrap();
        close(rg::parse_r128(r[0].as_str().unwrap()), opt(&r[1]), &format!("r128 {:?}", r[0]));
    }
    for case in arr(&v, "tags") {
        let got = rg::from_tags(&pairs(case.get("tags").unwrap()), &pairs(case.get("stream").unwrap()));
        same_tags(&got, case.get("out").unwrap(), &format!("{case:?}"));
    }
    for row in arr(&v, "probes") {
        let r = row.as_array().unwrap();
        same_tags(&rg::tags_of_probe(r[0].as_str().unwrap()), &r[1], r[0].as_str().unwrap());
    }
    for row in arr(&v, "rounding") {
        let r = row.as_array().unwrap();
        let x = r[0].as_f64().unwrap();
        assert_eq!(rg::round2(x), r[1].as_f64().unwrap(), "round2 {x}");
        assert_eq!(rg::floor2(x), r[2].as_f64().unwrap(), "floor2 {x}");
        assert_eq!(rg::fmt_db(x), r[3].as_str().unwrap(), "fmt_db {x}");
    }
    for row in arr(&v, "peaks") {
        let r = row.as_array().unwrap();
        close(Some(rg::db_of_peak(r[0].as_f64().unwrap())), opt(&r[1]), "db_of_peak");
    }
    let texts = v.get("texts").unwrap();
    assert_eq!(rg::NOT_KNOWN, text(texts, "not_known"));
    assert_eq!(rg::NOT_PLAYING, text(texts, "not_playing"));
    assert_eq!(rg::CHANGES, text(texts, "changes"));
    assert_eq!(rg::NO_METER, text(texts, "no_meter"));
    let modes: Vec<&str> = arr(texts, "modes").iter().map(|m| m.as_str().unwrap()).collect();
    assert_eq!(modes, rg::MODES);
}

#[test]
fn replaygain_chooses_the_gain_and_says_it_as_python_does() {
    let v = load("python_replaygain.json");
    for row in arr(&v, "loudness") {
        let r = row.as_array().unwrap();
        close(rg::gain_from_loudness(r[0].as_f64().unwrap()), opt(&r[1]), "gain_from_loudness");
    }
    for case in arr(&v, "albums") {
        let songs: Vec<Measured> = arr(case, "songs").iter().map(|s| measured(s).unwrap()).collect();
        let want = case.get("out").unwrap();
        match rg::album_measured(&songs) {
            None => assert!(want.is_null(), "{case:?}"),
            Some(m) => {
                close(Some(m.lufs), want.get("lufs").unwrap().as_f64(), "album lufs");
                close(m.peak_db, opt(want.get("peak_db").unwrap()), "album peak");
                close(Some(m.duration), want.get("duration").unwrap().as_f64(), "album duration");
            }
        }
    }
    let cases = arr(&v, "choose");
    assert!(cases.len() > 100);
    for case in cases {
        let tags = case.get("tags").filter(|t| !t.is_null()).map(tag_gain).unwrap_or_default();
        let known = Known { tags, measured: measured(case.get("measured").unwrap()), album: measured(case.get("album").unwrap()) };
        let mode = text(case, "mode");
        let preamp = opt(case.get("preamp").unwrap()).unwrap_or(f64::NAN);
        let prevent = case.get("prevent").unwrap().as_bool().unwrap();
        let got = rg::choose(mode, Some(&known), preamp, prevent);
        let want = case.get("out").unwrap();
        let what = format!("{case:?}");
        match &got {
            None => assert!(want.is_null(), "{what}"),
            Some(a) => {
                close(Some(a.gain_db), want.get("gain_db").unwrap().as_f64(), &what);
                assert_eq!(a.kind, text(want, "kind"), "{what}");
                assert_eq!(a.source, text(want, "source"), "{what}");
                close(Some(a.preamp_db), want.get("preamp_db").unwrap().as_f64(), &what);
                close(a.lowered_from, opt(want.get("lowered_from").unwrap()), &what);
                assert_eq!(a.fallback, want.get("fallback").unwrap().as_bool().unwrap(), "{what}");
            }
        }
        assert_eq!(rg::volume_filter(got.as_ref()).as_deref(), case.get("filter").unwrap().as_str(), "{what}");
        assert_eq!(rg::changes(got.as_ref()), case.get("changes").unwrap().as_bool().unwrap(), "{what}");
        assert_eq!(rg::row_text(mode, got.as_ref(), true), text(case, "row"), "{what}");
        assert_eq!(rg::row_text(mode, got.as_ref(), false), text(case, "idle"), "{what}");
    }
    assert!(rg::choose("Track", None, 0.0, true).is_none());
}

#[test]
fn replaygain_reads_ffmpegs_meter_as_python_does() {
    let v = load("python_replaygain.json");
    for case in arr(&v, "meters") {
        let m = rg::meter_of_help(text(case, "help"));
        let want: Vec<bool> = arr(case, "out").iter().map(|b| b.as_bool().unwrap()).collect();
        assert_eq!(vec![m.present, m.peak, m.quiet], want, "{case:?}");
        if m.present {
            let filters: Vec<String> = [1, 2, 6].iter().map(|c| rg::measure_filter(&m, *c)).collect();
            let want: Vec<&str> = arr(case, "filters").iter().map(|f| f.as_str().unwrap()).collect();
            assert_eq!(filters, want);
        }
    }
    for row in arr(&v, "logs") {
        let r = row.as_array().unwrap();
        let got = rg::parse_measurement(r[0].as_str().unwrap());
        match (&got, r[1].is_null()) {
            (None, true) => {}
            (Some((lufs, peak)), false) => {
                let w = r[1].as_array().unwrap();
                close(Some(*lufs), w[0].as_f64(), "lufs");
                close(*peak, opt(&w[1]), "peak");
            }
            _ => panic!("{:?}: {got:?} != {:?}", r[0], r[1]),
        }
    }
    let full = Meter { present: true, peak: true, quiet: true };
    let args = rg::measure_args("a b.flac", &full, 1).join(" ");
    assert!(args.contains("-i a b.flac") && args.contains("pan=stereo|c0=c0|c1=c0,ebur128=peak=true:framelog=quiet"), "{args}");
    assert!(args.ends_with("-f null -") && args.contains("-v info"), "{args}");
}

// ---------------------------------------------------------------------- dither ---

fn u64_of(v: &Value) -> u64 {
    v.as_str().unwrap().parse::<u64>().unwrap()
}

fn ints(v: &Value) -> Vec<i64> {
    v.as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect()
}

fn samples(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|x| if x.is_null() { f64::NAN } else { x.as_f64().unwrap() }).collect()
}

#[test]
fn dither_gives_pythons_integers() {
    let v = load("python_dither.json");
    for row in arr(&v, "splitmix") {
        let r = row.as_array().unwrap();
        assert_eq!(dither::splitmix(r[1].as_i64().unwrap() as u64, u64_of(&r[0])), u64_of(&r[2]), "{row:?}");
    }
    for row in arr(&v, "fixed") {
        let r = row.as_array().unwrap();
        let want: i64 = r[2].as_str().unwrap().parse().unwrap();
        assert_eq!(dither::fixed(r[0].as_f64().unwrap(), r[1].as_i64().unwrap() as u32), want, "{row:?}");
    }
    let cases = arr(&v, "cases");
    assert_eq!(cases.len(), 24);
    for case in cases {
        let bits = case.get("bits").unwrap().as_i64().unwrap() as u32;
        let mode = dither::Mode::from_name(text(case, "mode"));
        let channels = case.get("channels").unwrap().as_i64().unwrap() as usize;
        let mut d = Dither::new(u64_of(case.get("seed").unwrap()), channels);
        let got: Vec<i64> = d.quantise(&samples(case.get("samples").unwrap()), bits, mode).into_iter().map(i64::from).collect();
        assert_eq!(got, ints(case.get("out").unwrap()), "{bits}-bit {mode:?} seed {}", text(case, "seed"));
        assert_eq!(d.state(), ints(case.get("state").unwrap()), "state");
    }
    // a stream in several blocks goes on where it stopped
    let stream = v.get("stream").unwrap();
    let x = samples(stream.get("samples").unwrap());
    let mut d = Dither::new(u64_of(stream.get("seed").unwrap()), 2);
    let mut pos = 0;
    for block in arr(stream, "blocks") {
        let n = block.get("frames").unwrap().as_i64().unwrap() as usize * 2;
        let got: Vec<i64> = d.quantise(&x[pos..pos + n], 16, dither::Mode::Shaped).into_iter().map(i64::from).collect();
        assert_eq!(got, ints(block.get("out").unwrap()));
        assert_eq!(d.state(), ints(block.get("state").unwrap()));
        pos += n;
    }
    for case in arr(&v, "round") {
        let bits = case.get("bits").unwrap().as_i64().unwrap() as u32;
        let got: Vec<i64> = samples(case.get("samples").unwrap()).iter().map(|x| dither::round_sample(*x, bits) as i64).collect();
        assert_eq!(got, ints(case.get("out").unwrap()), "round {bits}");
    }
    let modes: Vec<&str> = arr(&v, "modes").iter().map(|m| m.as_str().unwrap()).collect();
    assert_eq!(modes, dither::MODES);
    assert_eq!(dither::DEFAULT, text(&v, "default"));
    for row in arr(&v, "clean") {
        let r = row.as_array().unwrap();
        assert_eq!(dither::clean_mode(r[0].as_str().unwrap()), r[1].as_str().unwrap());
        assert_eq!(dither::Mode::from_name(r[0].as_str().unwrap()).name(), r[1].as_str().unwrap());
    }
}

#[test]
fn dither_is_small_centred_and_shaped() {
    // a quiet 1 kHz tone as 16-bit integers: TPDF adds about half an LSB of noise, evenly;
    // noise shaping adds more in all, but far less below 4 kHz
    let n = 44_100usize;
    let tone: Vec<f64> = (0..n).flat_map(|i| {
        let x = 0.25 * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 44_100.0).sin();
        [x, x]
    }).collect();
    let low_power = |err: &[f64]| {
        // the error through a 16-sample moving average, twice (a crude low-pass at about 1 kHz)
        let smooth = |x: &[f64]| -> Vec<f64> { x.windows(16).map(|w| w.iter().sum::<f64>() / 16.0).collect() };
        let y = smooth(&smooth(err));
        y.iter().map(|v| v * v).sum::<f64>() / y.len() as f64
    };
    let mut results = vec![];
    for mode in [dither::Mode::Tpdf, dither::Mode::Shaped] {
        let q = Dither::new(7, 2).quantise(&tone, 16, mode);
        let err: Vec<f64> = q.iter().step_by(2).zip(tone.iter().step_by(2)).map(|(q, x)| *q as f64 - x * 32768.0).collect();
        let mean = err.iter().sum::<f64>() / err.len() as f64;
        let rms = (err.iter().map(|e| e * e).sum::<f64>() / err.len() as f64).sqrt();
        assert!(mean.abs() < 0.02, "{mode:?} mean {mean}");
        // TPDF: the dither (±1) and the rounding (±0.5); shaped: three such errors, weighted 1, 2, 1
        assert!(err.iter().all(|e| e.abs() <= if mode == dither::Mode::Tpdf { 1.5 } else { 6.0 }), "{mode:?}");
        results.push((rms, low_power(&err)));
    }
    assert!((results[0].0 - 0.5).abs() < 0.03, "TPDF rms {}", results[0].0);
    assert!(results[1].0 > results[0].0, "shaping adds noise in all");
    assert!(results[1].1 < 0.2 * results[0].1, "shaping moves it out of the low band: {results:?}");
}

// -------------------------------------------------------------------- audioout ---

fn song(v: &Value) -> Song {
    let a = v.as_array().unwrap();
    Song {
        rate: a[0].as_i64().unwrap() as u32,
        channels: a[1].as_i64().unwrap() as u32,
        bits: a[2].as_i64().unwrap() as u32,
        is_float: a[3].as_bool().unwrap(),
        is_lossy: a[4].as_bool().unwrap(),
    }
}

#[test]
fn audioout_decides_and_says_what_python_does() {
    let v = load("python_audioout.json");
    let list = |key: &str| -> Vec<String> { arr(&v, key).iter().map(|x| x.as_str().unwrap().to_string()).collect() };
    assert_eq!(list("qualities"), audioout::QUALITIES);
    assert_eq!(text(&v, "default_quality"), audioout::DEFAULT_QUALITY);
    assert_eq!(list("resample_choices"), audioout::RESAMPLE_CHOICES);
    assert_eq!(list("output_formats"), audioout::OUTPUT_FORMATS);
    for row in arr(&v, "filters") {
        let r = row.as_array().unwrap();
        let got = audioout::resample_filter(r[0].as_i64().unwrap() as u32, r[1].as_str().unwrap(), r[2].as_bool().unwrap());
        assert_eq!(got, r[3].as_str().unwrap());
    }
    for row in arr(&v, "fixed") {
        let r = row.as_array().unwrap();
        assert_eq!(audioout::fixed_rate(r[0].as_str().unwrap()) as i64, r[1].as_i64().unwrap(), "{row:?}");
    }
    for row in arr(&v, "usable") {
        let r = row.as_array().unwrap();
        let rates: Vec<u32> = r[1].as_array().unwrap().iter().map(|x| x.as_i64().unwrap() as u32).collect();
        assert_eq!(audioout::fixed_usable(r[0].as_i64().unwrap() as u32, &rates), r[2].as_bool().unwrap(), "{row:?}");
    }
    for row in arr(&v, "resampling") {
        let r = row.as_array().unwrap();
        let got = audioout::resampling_text(
            r[0].as_i64().unwrap() as u32,
            r[1].as_i64().unwrap() as u32,
            r[2].as_bool().unwrap(),
            r[3].as_str().unwrap(),
            r[4].as_i64().unwrap() as u32,
        );
        assert_eq!(got, r[5].as_str().unwrap(), "{row:?}");
    }
    for row in arr(&v, "wanted") {
        let r = row.as_array().unwrap();
        assert_eq!(audioout::wanted_format(r[0].as_str().unwrap()).name(), r[1].as_str().unwrap());
    }
    for row in arr(&v, "pick") {
        let r = row.as_array().unwrap();
        let Some(wanted) = Format::from_name(r[0].as_str().unwrap()) else { continue };
        let offered: Vec<Format> = r[1].as_array().unwrap().iter().filter_map(|f| Format::from_name(f.as_str().unwrap())).collect();
        assert_eq!(audioout::pick_format(wanted, &offered).name(), r[2].as_str().unwrap(), "{row:?}");
    }
    for row in arr(&v, "notes") {
        let r = row.as_array().unwrap();
        let (Some(w), Some(g)) = (Format::from_name(r[0].as_str().unwrap()), Format::from_name(r[1].as_str().unwrap())) else {
            continue;
        };
        assert_eq!(audioout::format_note(w, g), r[2].as_str().unwrap());
    }
    for row in arr(&v, "fit") {
        let r = row.as_array().unwrap();
        let f = Format::from_name(r[1].as_str().unwrap()).unwrap();
        assert_eq!(audioout::exact_fit(&song(&r[0]), f), r[2].as_bool().unwrap(), "{row:?}");
    }
    for case in arr(&v, "status") {
        let s = song(case.get("song").unwrap());
        let modes: Vec<Mode> = arr(case, "modes")
            .iter()
            .map(|m| {
                let m = m.as_array().unwrap();
                Mode::new(
                    Format::from_name(m[0].as_str().unwrap()).unwrap(),
                    m[1].as_i64().unwrap() as u32,
                    m[2].as_i64().unwrap() as u32,
                    m[3].as_i64().unwrap() as u32,
                )
            })
            .collect();
        let plan = bitperfect::plan(&s, &modes, "");
        let access = Access::from_name(text(case, "access")).unwrap();
        let more: Vec<String> = arr(case, "more").iter().map(|m| m.as_str().unwrap().to_string()).collect();
        let eq_on = case.get("eq_on").unwrap().as_bool().unwrap();
        let device = text(case, "device");
        assert_eq!(audioout::status(Some(&s), Some(&plan), access, device, true, eq_on, &more), text(case, "out"), "{case:?}");
        assert_eq!(audioout::status(Some(&s), Some(&plan), access, device, false, eq_on, &more), text(case, "off"));
    }
    let idle = list("idle");
    let more = vec![rg::CHANGES.to_string()];
    assert_eq!(audioout::status(None, None, Access::Direct, "", true, false, &more), idle[0]);
    assert_eq!(audioout::status(None, None, Access::Direct, "", false, true, &more), idle[1]);
    for row in arr(&v, "fixed_reason") {
        let r = row.as_array().unwrap();
        let n = |i: usize| r[i].as_i64().unwrap() as u32;
        assert_eq!(audioout::fixed_reason(n(0), n(1), n(2)), r[3].as_str().unwrap(), "{row:?}");
    }
    let controls = v.get("controls").unwrap();
    let pair = |v: &Value| -> (bool, String) {
        let a = v.as_array().unwrap();
        (a[0].as_bool().unwrap(), a[1].as_str().unwrap().to_string())
    };
    for (i, on) in [false, true].into_iter().enumerate() {
        let (ok, why) = audioout::volume_control(on);
        assert_eq!((ok, why.to_string()), pair(&arr(controls, "volume")[i]));
        let (ok, why) = audioout::format_control(on);
        assert_eq!((ok, why.to_string()), pair(&arr(controls, "format")[i]));
    }
    for row in arr(controls, "dither") {
        let r = row.as_array().unwrap();
        let in_use = Format::from_name(r[2].as_str().unwrap());
        let (ok, why) = audioout::dither_control(r[0].as_str().unwrap(), r[1].as_bool().unwrap(), in_use);
        assert_eq!((ok, why.to_string()), pair(&r[3]), "{row:?}");
    }
}

// ------------------------------------------------- the table, and a real song ---

fn track(path: &str, size: i64, mtime_ns: i64, duration: f64, channels: i64) -> Track {
    Track { path: path.into(), size, mtime_ns, duration, channels, ..Default::default() }
}

#[test]
fn the_loudness_table_keeps_measurements_and_the_job_fills_it() {
    let dir = std::env::temp_dir().join(format!("rhr-loudness-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("library.sqlite");
    let store = LoudnessStore::open(Some(&db)).unwrap();
    let tracks = vec![track("/m/a.flac", 10, 1, 200.0, 2), track("/m/b.flac", 20, 2, 100.0, 1), track("/m/c.flac", 30, 3, 50.0, 2)];
    assert_eq!(store.todo(&tracks).len(), 3);
    let mut seen = vec![];
    let measure = |path: &str, duration: f64, channels: u32| {
        if path.ends_with("c.flac") {
            return Err(rg::MeasureError("no".into()));
        }
        Ok(Measured { lufs: -10.0 - channels as f64, peak_db: Some(-1.0), duration })
    };
    let tags = |path: &str| if path.ends_with("a.flac") { TagGain { track_gain: Some(-3.0), ..Default::default() } } else { TagGain::default() };
    let res = rg::run_measurement(
        &tracks,
        &store,
        None,
        &mut |i, n, p, m| seen.push((i, n, p.to_string(), m.copied())),
        std::time::Duration::ZERO,
        &measure,
        &tags,
    );
    assert_eq!(res, (1, 1, 1));
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[1].3, Some(Measured { lufs: -11.0, peak_db: Some(-1.0), duration: 100.0 }));
    assert!(seen[0].3.is_none() && seen[2].3.is_none());
    assert_eq!(store.counts(), (1, 1));
    assert!(store.get("/m/a.flac").is_none(), "a tagged song is not measured");
    assert_eq!(store.get("/m/b.flac").unwrap().lufs, -11.0);
    assert_eq!(store.all().len(), 1);
    // done songs are not looked at again; a changed file is, and the failed one too
    let mut again = tracks.clone();
    again[1].size = 21;
    let todo: Vec<String> = store.todo(&again).into_iter().map(|t| t.path).collect();
    assert_eq!(todo, vec!["/m/b.flac".to_string(), "/m/c.flac".to_string()]);
    // another store on the same file sees the rows (the engine's thread reads what the job wrote)
    assert_eq!(LoudnessStore::open(Some(&db)).unwrap().all().len(), 1);
    assert_eq!(store.forget(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 2.50.3: loudness another computer left on the drive can come in while the measurement runs;
/// the songs still to come are then not measured again.
#[test]
fn songs_measured_elsewhere_meanwhile_are_not_measured_2503() {
    let dir = std::env::temp_dir().join(format!("rhr-loudness-meanwhile-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("library.sqlite");
    let store = LoudnessStore::open(Some(&db)).unwrap();
    let tracks = [track("/m/a.flac", 10, 1, 200.0, 2), track("/m/b.flac", 20, 2, 100.0, 2), track("/m/c.flac", 30, 3, 50.0, 2)];
    let calls = std::cell::RefCell::new(Vec::new());
    let measure = |path: &str, duration: f64, _: u32| {
        calls.borrow_mut().push(path.to_string());
        if path.ends_with("a.flac") {
            let other = LoudnessStore::open(Some(&db)).unwrap();
            other.put("/m/b.flac", 20, 2, Some(&Measured { lufs: -20.0, peak_db: None, duration })).unwrap();
            other.put("/m/c.flac", 31, 3, Some(&Measured { lufs: -20.0, peak_db: None, duration })).unwrap(); // before it changed
        }
        Ok(Measured { lufs: -10.0, peak_db: None, duration })
    };
    let mut steps = 0;
    let res = rg::run_measurement(&tracks, &store, None, &mut |_, _, _, _| steps += 1, std::time::Duration::ZERO, &measure, &|_| TagGain::default());
    assert_eq!(*calls.borrow(), ["/m/a.flac", "/m/c.flac"]);
    assert_eq!((res, steps), ((2, 0, 0), 3));
    assert_eq!(store.get("/m/b.flac").unwrap().lufs, -20.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ffmpeg_measures_a_tone_and_its_tags_are_read() {
    let m = rg::meter();
    if !m.present {
        eprintln!("this FFmpeg has no ebur128 filter: skipped");
        return;
    }
    let dir = std::env::temp_dir().join(format!("rhr-measure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let make = |name: &str, volume: &str, extra: &[&str]| -> String {
        let p = dir.join(name);
        let st = realhires::probe::command(realhires::probe::tool("ffmpeg"))
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("sine=frequency=1000:sample_rate=44100:duration=4,volume={volume}"))
            .args(["-ac", "2"])
            .args(extra)
            .arg(&p)
            .status()
            .unwrap();
        assert!(st.success());
        p.to_string_lossy().into_owned()
    };
    // FFmpeg's sine is 1/8 of full scale; times 4, and 3 dB lower in each of the two channels it is
    // spread over: peaks at −9 dBFS, and a 1 kHz tone of that level in both channels reads about −9 LUFS
    let loud = make("loud.flac", "4", &[]);
    let quiet = make("quiet.flac", "0.5", &[]);
    let a = rg::measure(&loud, 4.0, 2).unwrap();
    let b = rg::measure(&quiet, 4.0, 2).unwrap();
    assert!((a.lufs - b.lufs - 18.06).abs() < 0.3, "{a:?} {b:?}");
    assert!((a.lufs + 9.0).abs() < 1.0, "{a:?}");
    if m.peak {
        assert!((a.peak_db.unwrap() + 9.03).abs() < 0.3, "{a:?}");
    } else {
        assert!(a.peak_db.is_some(), "volumedetect gives the peak: {a:?}");
    }
    assert_eq!(a.duration, 4.0);
    let gain = rg::gain_from_loudness(a.lufs).unwrap();
    assert!((gain + 9.0).abs() < 1.0, "{gain}");
    assert!(rg::measure(&dir.join("missing.flac").to_string_lossy(), 1.0, 2).is_err());
    // tags written by FFmpeg come back
    let tagged = make(
        "tagged.flac",
        "1",
        &["-metadata", "REPLAYGAIN_TRACK_GAIN=-6.48 dB", "-metadata", "REPLAYGAIN_TRACK_PEAK=0.988553", "-metadata", "REPLAYGAIN_ALBUM_GAIN=-5.10 dB"],
    );
    let t = rg::read_tags(&tagged);
    assert_eq!((t.track_gain, t.track_peak, t.album_gain, t.album_peak), (Some(-6.48), Some(0.988553), Some(-5.1), None));
    assert!(!rg::read_tags(&loud).any());
    assert!(!rg::read_tags("/nowhere/x.flac").any());
    let _ = std::fs::remove_dir_all(&dir);
}
