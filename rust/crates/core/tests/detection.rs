//! End-to-end detection tests on synthetic real and fake hi-res files.
//!
//! These replaced the Python version's `tests/test_detection.py` when
//! development moved to Rust only (2026-12-03): the same files, the same
//! expectations.  They need FFmpeg (bundled or on PATH).

mod common {
    pub mod synth;
}

use common::synth::{library, Rng};
use realhires::analysis::{BitDepthAccumulator, GridAccumulator, BIT_THRESHOLD, GRID_STRENGTH};
use realhires::fix::{ffmpeg_command, plan_fix};
use realhires::settings::Settings;
use realhires::verdict::{analyze_file, FileResult, Verdict};

fn analyse(name: &str) -> FileResult {
    let path = library().1.get(name).unwrap_or_else(|| panic!("no file {name} in the library"));
    analyze_file(path, None, false, false, None)
}

/// The MP3-sourced files, or None when this FFmpeg has no MP3 encoder.
fn analyse_mp3(name: &str) -> Option<FileResult> {
    if !library().1.contains_key(name) {
        eprintln!("skipped: this FFmpeg build has no MP3 encoder");
        return None;
    }
    Some(analyse(name))
}

#[test]
fn real_hires() {
    for name in ["real_24_96", "real_24_192", "real_24_48"] {
        let r = analyse(name);
        assert_eq!(r.verdict, Verdict::Real, "{name}: {:?}", r.reasons);
        assert_eq!(r.effective_bits, Some(24), "{name}");
        assert_eq!(r.upsampled_from, None, "{name}");
        assert_eq!(r.grid_step, None, "{name}");
    }
}

#[test]
fn hires_by_bit_depth_only_says_so() {
    // A genuine 24-bit file at 48 kHz is hi-res only because of its bit depth.
    let r = analyse("real_24_48");
    assert_eq!(r.verdict, Verdict::Real);
    assert_eq!(r.summary, "Genuine 24-bit at standard 48 kHz: hi-res by bit depth only");
    assert!(r.reasons.iter().any(|x| x.starts_with("Hi-res by bit depth only: 48 kHz")), "{:?}", r.reasons);
    assert!(!analyse("real_24_96").summary.contains("bit depth only"));
}

#[test]
fn upsampled_detected_with_source_rate() {
    for (name, source) in [("fake_up_44_to_96", 44100), ("fake_up_48_to_96", 48000), ("fake_up_96_to_192", 96000)] {
        let r = analyse(name);
        assert_eq!(r.verdict, Verdict::Fake, "{name}: {:?}", r.reasons);
        assert_eq!(r.upsampled_from, Some(source), "{name}");
        assert_eq!(r.true_rate, Some(source), "{name}");
    }
}

#[test]
fn upsampled_with_soft_resampler_finds_source_rate() {
    // FFmpeg's default resampler has a soft transition that reaches past 24 kHz;
    // its -6 dB point still sits on the 22.05 kHz Nyquist of the 44.1 kHz source.
    let r = analyse("fake_up_44_to_192");
    assert_eq!(r.verdict, Verdict::Fake, "{:?}", r.reasons);
    assert_eq!(r.upsampled_from, Some(44100));
    assert!(r.bandwidth_hz.unwrap() <= 22050.0, "{:?}", r.bandwidth_hz);
}

#[test]
fn soft_resampler_48_to_96_is_caught() {
    // Its narrow cliff is only ~18 dB; the deep cliff and the 16-bit grid that a
    // 2x upsample keeps in every second sample give it away.
    let r = analyse("fake_up_48_to_96_swr");
    assert_eq!(r.verdict, Verdict::Fake, "{:?}", r.reasons);
    assert_eq!(r.upsampled_from, Some(48000));
    assert_eq!(r.estimated(), "16/48");
}

#[test]
fn padded_bit_depth() {
    for name in ["fake_padded_16_in_24", "fake_padded_16_in_float"] {
        let r = analyse(name);
        assert_eq!(r.verdict, Verdict::Fake, "{name}: {:?}", r.reasons);
        assert_eq!(r.effective_bits, Some(16), "{name}");
        assert_eq!(r.upsampled_from, None, "{name}: the spectrum is genuinely full-band");
        assert!(r.estimated().starts_with("16/"), "{name}: {}", r.estimated());
    }
}

#[test]
fn gain_or_dither_on_16_bit_master() {
    // The low bits are full (so the lowest-set-bit test sees 24 bits), but every
    // sample sits on the grid of the 16-bit master's steps.
    for (name, gain) in [("fake_gain_16_to_24", -3.0), ("fake_dither_16_to_24", 0.0), ("fake_gain_16_to_float", -1.5)] {
        let r = analyse(name);
        assert_eq!(r.verdict, Verdict::Fake, "{name}: {:?}", r.reasons);
        assert_eq!(r.grid_bits, Some(16), "{name}");
        assert_eq!(r.effective_bits, Some(16), "{name}");
        assert!((r.grid_gain_db.unwrap() - gain).abs() < 0.1, "{name}: {:?}", r.grid_gain_db);
        assert_eq!(r.estimated(), "16/44.1", "{name}");
        assert!(r.reasons[0].contains("grid"), "{name}: {:?}", r.reasons);
    }
}

#[test]
fn fix_plan_for_grid_files() {
    let cfg = Settings::default();
    let plan = plan_fix(&analyse("fake_gain_16_to_24"), &cfg).expect("a plan");
    assert_eq!((plan.target_bits, plan.target_rate), (16, 44100));
    assert!(plan.dither && ffmpeg_command(&plan, "x.flac").join(" ").contains("dither_method=triangular"));
    let plan = plan_fix(&analyse("fake_dither_16_to_24"), &cfg).expect("a plan");
    assert_eq!(plan.target_bits, 16);
    assert!(!plan.dither, "it rounds back exactly");
    let cmd = ffmpeg_command(&plan, "x.wav").join(" ");
    assert!(cmd.contains("aformat=sample_fmts=flt") && !cmd.contains("dither_method"), "{cmd}");
}

#[test]
fn analog_transfer_with_converter_noise_is_real() {
    let r = analyse("analog_transfer_96");
    assert_eq!(r.verdict, Verdict::Real, "{:?}", r.reasons);
    assert!(r.bandwidth_hz.unwrap() < 24500.0);
    assert!(r.notes.iter().any(|n| n.contains("noise floor")), "{:?}", r.notes);
}

#[test]
fn dull_upsample_with_converter_noise_is_fake() {
    // The 48 kHz master's own converter noise stops dead at 24 kHz.
    let r = analyse("fake_dull_up_48_to_96");
    assert_eq!(r.verdict, Verdict::Fake, "{:?}", r.reasons);
    assert_eq!(r.upsampled_from, Some(48000));
}

/// Interleaved stereo i32 samples from a function of the random generator.
fn block(rng: &mut Rng, frames: usize, mut f: impl FnMut(&mut Rng) -> i64) -> Vec<i32> {
    (0..frames * 2).map(|_| f(rng) as i32).collect()
}

#[test]
fn grid_accumulator() {
    let mut rng = Rng::new(4);
    let gain = 10f64.powf(-2.5 / 20.0);
    let mut peak = 0i64;
    let on_grid = block(&mut rng, 200_000, |rng| {
        let k = rng.laplace(3000.0).round_ties_even().clamp(-32768.0, 32767.0);
        let (a, b) = (rng.random(), rng.random());
        let v = (k * 256.0 * gain + a - b).round_ties_even() as i64;
        peak = peak.max(v.abs());
        v << 8
    });
    let mut acc = GridAccumulator::new(2);
    acc.update(&on_grid);
    let g = acc.result(peak << 8, GRID_STRENGTH).expect("a grid");
    assert_eq!(g.bits, 16);
    assert!((g.gain_db + 2.5).abs() < 0.05, "{}", g.gain_db);

    let real = block(&mut rng, 200_000, |rng| {
        let v = rng.laplace(3000.0 * 256.0).round_ties_even().clamp(-8388608.0, 8388607.0) as i64;
        v << 8
    });
    let mut acc = GridAccumulator::new(2);
    acc.update(&real);
    assert!(acc.result(i32::MAX as i64, GRID_STRENGTH).is_none());
}

#[test]
fn bit_accumulator_counts_lsb() {
    let mut rng = Rng::new(1);
    let mut acc = BitDepthAccumulator::default();
    let x: Vec<i32> = (0..10_000).map(|_| (((rng.next_u64() % 65536) as i64 - 32768) << 16) as i32).collect();
    acc.update(&x);
    assert_eq!(acc.effective_bits(BIT_THRESHOLD), Some(16));
    let mut acc = BitDepthAccumulator::default();
    let x: Vec<i32> = (0..10_000).map(|_| (((rng.next_u64() % (1 << 24)) as i64 - (1 << 23)) << 8) as i32).collect();
    acc.update(&x);
    assert_eq!(acc.effective_bits(BIT_THRESHOLD), Some(24));
}

#[test]
fn lossy_sourced_hires_is_fake_lossless() {
    let Some(r) = analyse_mp3("fake_from_mp3") else { return };
    assert_eq!(r.verdict, Verdict::FakeLossless, "{:?}", r.reasons);
    assert!(r.flags.iter().any(|f| f == "lossy-source"), "{:?}", r.flags);
    assert!(r.summary.to_lowercase().contains("lossy"), "{}", r.summary);
    let cut = r.lossy_cutoff_hz.expect("a lossy cut-off");
    assert!(14000.0 < cut && cut < 20300.0, "{cut}");
    assert!(r.estimated().starts_with("lossy"), "{}", r.estimated());
}

#[test]
fn fake_flac_at_cd_resolution() {
    let Some(r) = analyse_mp3("fake_flac_cd") else { return };
    assert_eq!(r.verdict, Verdict::FakeLossless, "{:?}", r.reasons);
    assert_eq!(r.claimed(), "16/44.1");
    assert!(r.summary.starts_with("Made from a lossy file"), "{}", r.summary);
}

#[test]
fn lossy_format() {
    let Some(r) = analyse_mp3("lossy_mp3") else { return };
    assert_eq!(r.verdict, Verdict::Lossy);
}

#[test]
fn cd_quality_is_not_hires() {
    let r = analyse("cd_16_44");
    assert_eq!(r.verdict, Verdict::NotHires, "{:?}", r.reasons);
    assert_eq!(r.effective_bits, Some(16));
    assert!(r.bandwidth_hz.unwrap() > 20000.0);
}

#[test]
fn dull_recording_is_suspicious_not_fake() {
    // No content above ~10 kHz and only rounding noise above that: nothing proves
    // either way whether it was recorded at 96 kHz.
    let r = analyse("dull_96");
    assert_eq!(r.verdict, Verdict::Suspect, "{:?}", r.reasons);
    assert!(r.reasons[0].contains("rounding noise"), "{:?}", r.reasons);
}

#[test]
fn silence() {
    let r = analyse("silence");
    assert_eq!(r.verdict, Verdict::Suspect);
    assert!(r.reasons[0].contains("silence"), "{:?}", r.reasons);
}

#[test]
fn gui_plot_payload_is_compact() {
    let path = &library().1["fake_up_44_to_96"];
    let r = analyze_file(path, None, false, true, None);
    let p = r.plot.as_ref().expect("a plot");
    assert!(100 < p.freqs.len() && p.freqs.len() <= 900 && p.freqs.len() == p.db.len());
    assert_eq!(p.nyquist, 48000.0);
    assert!((p.bandwidth_hz - r.bandwidth_hz.unwrap()).abs() < 1.0);
    assert!(r.spectrum.is_none(), "full arrays are not kept unless asked for");
    assert!(r.to_dict().get("plot").is_none());
}
