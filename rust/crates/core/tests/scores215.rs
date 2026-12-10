//! 2.15 (issue #13 item 14): the DSP score, measured with the test sound (`fidelity::measure()`),
//! against stages whose effect is known: nothing, a gain, a delay, the equalizer's presets
//! (whose curve `eq::response()` gives), two channels swapped, saturation and a long echo.

use realhires::eq::{self, EqProcessor, EqState};
use realhires::fidelity::{self, dsp_score, measure, test_sound, Measured};

const RATE: u32 = 48_000;

/// The points taken off for the other changes.
fn s_other(m: &Measured) -> u32 {
    dsp_score(Some(m), &[]).lines.iter().filter(|l| l.starts_with("Compression")).count() as u32
}

fn run(f: impl Fn(&mut Vec<f32>)) -> Measured {
    let x = test_sound(RATE);
    let mut y = x.clone();
    f(&mut y);
    measure(&x, &y, RATE)
}

#[test]
fn the_test_sound_is_pink_noise_at_its_level_and_always_the_same_215() {
    let x = test_sound(RATE);
    assert_eq!(x.len(), (RATE as f64 * fidelity::TEST_SECONDS) as usize * 2);
    assert_eq!(x, test_sound(RATE), "the same every time");
    let rms = (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt();
    assert!((20.0 * rms.log10() - fidelity::TEST_LEVEL_DB).abs() < 0.1, "{rms}");
    assert!(x.iter().all(|v| v.abs() < 1.0), "room for boosts");
    // the channels are independent
    let n = x.len() / 2;
    let dot: f64 = (0..n).map(|i| x[2 * i] as f64 * x[2 * i + 1] as f64).sum::<f64>() / n as f64;
    assert!(dot.abs() / rms.powi(2) < 0.05, "{dot}");
    // pink: about as much power per octave low as high (the bands are flat)
    let m = measure(&x, &x, RATE);
    assert!(m.tone_db < 0.05 && m.level_db.abs() < 0.05 && m.other_db <= -90.0, "{m:?}");
}

#[test]
fn nothing_gain_and_delay_are_measured_as_they_are_215() {
    let same = run(|_| {});
    assert_eq!(dsp_score(Some(&same), &[]).points, 100);
    assert_eq!(dsp_score(Some(&same), &[]).word, "Untouched");
    assert!(dsp_score(Some(&same), &[]).lines.is_empty());

    let quieter = run(|y| y.iter_mut().for_each(|v| *v *= 0.5));
    assert!((quieter.level_db + 6.02).abs() < 0.05, "{quieter:?}");
    assert!(quieter.tone_db < 0.05 && quieter.other_db < -60.0, "{quieter:?}");
    let s = dsp_score(Some(&quieter), &[]);
    assert_eq!(s.lines, ["The level changes by −6.0 dB (−6)"]);
    assert_eq!((s.points, s.word), (94, "Slight"));

    // a latency (a plugin's look-ahead) is taken out: nothing else changes
    let later = run(|y| {
        let d = 480 * 2;
        let x = y.clone();
        for i in 0..y.len() {
            y[i] = if i >= d { x[i - d] } else { 0.0 };
        }
    });
    assert_eq!(later.latency, 480);
    assert!(later.tone_db < 0.1 && later.level_db.abs() < 0.1 && later.other_db < -40.0, "{later:?}");
    assert_eq!(dsp_score(Some(&later), &[]).points, 100);
}

#[test]
fn the_equalizers_tone_change_follows_its_curve_215() {
    for preset in ["Bass Boost", "Treble Cut", "Vocal", "Rock", "Loudness", "Small Speakers", "Spoken Word"] {
        let mut st = EqState { enabled: true, ..Default::default() };
        st.apply_preset(preset);
        let m = run(|y| EqProcessor::new(&st, RATE as f64, 2).process(y));
        // what the curve says at the thirds of an octave: the highest above the lowest, and their mean
        let curve = eq::response(&st, RATE as f64);
        let at = |f: f64| curve.iter().min_by(|a, b| (a.0 - f).abs().total_cmp(&(b.0 - f).abs())).unwrap().1;
        let bands: Vec<f64> = (-16..=13).map(|i| 1000.0 * 2f64.powf(i as f64 / 3.0)).filter(|f| *f >= 25.0 && *f <= 18_000.0).collect();
        let dbs: Vec<f64> = bands.iter().map(|f| at(*f)).collect();
        let mean = dbs.iter().sum::<f64>() / dbs.len() as f64;
        let want = dbs.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - dbs.iter().cloned().fold(f64::INFINITY, f64::min);
        assert!((m.tone_db - want).abs() < 1.0, "{preset}: measured {m:?}, the curve says {want:.2} dB");
        assert!((m.level_db - mean).abs() < 1.0, "{preset}: level {m:?}, the curve's mean {mean:.2} dB");
        assert!(m.other_db < fidelity::OTHER_FLOOR_DB - 8.0, "{preset}: a filter is linear: {m:?}");
        assert_eq!(s_other(&m), 0, "{preset}: nothing taken off for other changes");
        let s = dsp_score(Some(&m), &[]);
        assert!(s.lines[0].starts_with("The tone changes by up to "), "{preset}: {:?}", s.lines);
        assert!(s.points < 100 && s.points >= 50, "{preset}: {s:?}");
    }
    // the bass boost is found where it is
    let mut st = EqState { enabled: true, ..Default::default() };
    st.apply_preset("Bass Boost");
    let m = run(|y| EqProcessor::new(&st, RATE as f64, 2).process(y));
    assert!(m.tone_hz < 200.0, "{m:?}");
}

#[test]
fn stereo_changes_saturation_and_echo_leave_a_difference_215() {
    let swapped = run(|y| y.chunks_exact_mut(2).for_each(|f| f.swap(0, 1)));
    assert!(swapped.other_db > -3.0, "{swapped:?}");
    let s = dsp_score(Some(&swapped), &[]);
    assert!(s.lines.iter().any(|l| l.starts_with("Compression, echo, stereo or other changes leave a difference at ")), "{s:?}");
    assert_eq!(s.word, "Heavy");

    let saturated = run(|y| y.iter_mut().for_each(|v| *v = (*v * 8.0).tanh() / 8.0));
    assert!(saturated.other_db > -35.0 && saturated.other_db < -3.0, "{saturated:?}");

    // an echo a second later (longer than the analysis window), at half the level
    let echo = run(|y| {
        let d = RATE as usize * 2;
        let x = y.clone();
        for i in d..y.len() {
            y[i] += 0.5 * x[i - d];
        }
    });
    assert_eq!(echo.latency, 0, "the direct sound comes first");
    assert!(echo.other_db > -12.0 && echo.other_db < -4.0, "{echo:?}");
}

#[test]
fn add_ons_are_named_and_taken_off_unmeasured_215() {
    let s = dsp_score(None, &["Test Gain".to_string()]);
    assert_eq!(s.lines, ["Add-ons process the sound (Test Gain); they cannot be measured without being heard (−10)"]);
    assert_eq!((s.points, s.word), (90, "Slight"));
    assert_eq!(dsp_score(None, &[]).points, 100);
    // a heavy chain never scores below 0
    let m = Measured { tone_db: 30.0, tone_hz: 63.0, level_db: -20.0, other_db: 0.0, latency: 0 };
    let s = dsp_score(Some(&m), &["A".into()]);
    assert_eq!(
        s.lines,
        [
            "The tone changes by up to 30.0 dB, around 63 Hz (−50)",
            "The level changes by −20.0 dB (−10)",
            "Compression, echo, stereo or other changes leave a difference at 0.0 dB (−30)",
            "Add-ons process the sound (A); they cannot be measured without being heard (−10)",
        ]
    );
    assert_eq!((s.points, s.word), (0, "Heavy"));
}
