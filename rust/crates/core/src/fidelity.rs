//! 2.15 (issue #13 item 14): the fidelity score, how faithfully the sound that leaves the
//! player follows the song's file, from 0 to 100 (bit-perfect playback with nothing on scores
//! 100), with every point taken off named in a sentence ("Resampled from 96 kHz to 48 kHz
//! (−10)"), so the score explains itself.  Playback info shows it at the top of its Output
//! column.
//!
//! The engine knows the path a song takes (`Facts`, filled in by the app from its output and
//! settings); `fidelity()` scores it.  The weights (`SOURCE` ... `CHANNELS`) were given to the
//! user on 2026-12-09: a lossy or fake source −15, the system mixer −10, resampling −10, a
//! lower bit depth −10, rounding to integers (with or without dither) −2, the volume below
//! 100 % −3, ReplayGain −3, and −10 each for the equalizer, the DSP chain and the VST plugins;
//! the add-ons that process the sound (2.7) are taken off like the plugins, and a song mixed
//! down to fewer channels like a resampled one.
//!
//! 2.28 (the user: "changing EQ doesn't change Fidelity score", "I want it to be accurate as
//! possible both fidelity and DSP"): once the DSP score has measured the equalizer, the DSP
//! chain and the VST plugins (`Facts::measured`), they are taken off together by how much they
//! change the sound, up to `PROCESSING_MAX`, instead of 10 each whatever they do; while they
//! are measured (or when they cannot be), the 10 each still hold.

use crate::bitperfect::{fmt_khz, Format};
use crate::verdict::Verdict;

/// A lossy file, or one the quality check found to be fake lossless or fake hi-res.
pub const SOURCE: u32 = 15;
/// The system's mixer (shared mode instead of the device for this app alone).
pub const MIXER: u32 = 10;
pub const RESAMPLING: u32 = 10;
/// The device gets fewer bits than the song has.
pub const BITS: u32 = 10;
/// The app rounds changed samples to an integer format (with dither or without).
pub const ROUNDING: u32 = 2;
/// The volume below 100 %, in software.
pub const VOLUME: u32 = 3;
pub const REPLAYGAIN: u32 = 3;
pub const EQUALIZER: u32 = 10;
pub const DSP: u32 = 10;
pub const VST: u32 = 10;
pub const ADDONS: u32 = 10;
/// A song of more channels than the output has, mixed down.
pub const CHANNELS: u32 = 10;
/// 2.28: the most the equalizer, the DSP chain and the VST plugins take off together when
/// measured (as much as their 10 each did): the points the DSP score takes off for them
/// (`TONE_MAX` + `LEVEL_MAX` + `OTHER_MAX` at most), scaled to this.
pub const PROCESSING_MAX: u32 = 30;
/// The stages measured together, as the fidelity score's sentence names them (by
/// `stages_of()`: 1 the equalizer, 2 the DSP chain, 4 the VST plugins).
pub const STAGES: [&str; 7] = [
    "the equalizer",
    "the DSP chain",
    "the equalizer and the DSP chain",
    "the VST plugins",
    "the equalizer and the VST plugins",
    "the DSP chain and the VST plugins",
    "the equalizer, the DSP chain and the VST plugins",
];

/// The words of a score: 100, 80 and above, 50 and above, below 50.
pub const WORDS: [&str; 4] = ["Bit-perfect", "High quality", "Changed", "Heavily changed"];
/// The rows' texts while no score can be given.
pub const NOT_PLAYING: &str = "Nothing is playing";
pub const NETWORK: &str = "Not scored: the songs play on a network player";

/// What the score is worked out from: the path the song playing takes now.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    /// a song is heard (false: nothing plays, so there is no score)
    pub playing: bool,
    /// the songs play on a network player (2.13), whose path this app does not know
    pub network: bool,
    /// the song's format as shown ("MP3") and whether it is lossy
    pub codec: String,
    pub lossy: bool,
    /// 2.58: another computer sent the song in its smaller version (`smaller.rs`)
    pub smaller: bool,
    /// the song's Quality Check verdict, when it was checked
    pub verdict: Option<Verdict>,
    /// the device is this app's alone (exclusive mode, an ALSA `hw:` device, CoreAudio at the
    /// song's rate), so no system mixer is in between
    pub exclusive: bool,
    pub song_rate: u32,
    pub out_rate: u32,
    /// the song's bits per sample (0: unknown) and whether it is float
    pub song_bits: u32,
    pub song_float: bool,
    /// the format the device gets
    pub out_format: Format,
    pub song_channels: u32,
    pub out_channels: u32,
    /// the setting `dither` in use ("Off", "TPDF", "Noise shaping")
    pub dither: String,
    /// the volume as the slider shows it (1.0 = 100 %; 0 when muted)
    pub volume: f64,
    /// the gain ReplayGain applies in dB (None or 0: none)
    pub replaygain_db: Option<f64>,
    /// the equalizer the song is heard with is on (the player's, the song's own, or the
    /// output device's paired preset)
    pub eq: bool,
    /// the DSP chain's active effects (0: off, or refused by FFmpeg)
    pub dsp: usize,
    /// the VST plugins and the add-ons that process the sound, by name
    pub vst: Vec<String>,
    pub addons: Vec<String>,
    /// 2.28: the DSP score's measurement of the equalizer, the DSP chain and the VST plugins
    /// in use (None: none of them is on, or it is not measured yet or could not be)
    pub measured: Option<Measured>,
}

impl Default for Facts {
    fn default() -> Self {
        Facts {
            playing: false,
            network: false,
            codec: String::new(),
            lossy: false,
            smaller: false,
            verdict: None,
            exclusive: false,
            song_rate: 0,
            out_rate: 0,
            song_bits: 0,
            song_float: false,
            out_format: Format::F32,
            song_channels: 2,
            out_channels: 2,
            dither: "TPDF".into(),
            volume: 1.0,
            replaygain_db: None,
            eq: false,
            dsp: 0,
            vst: vec![],
            addons: vec![],
            measured: None,
        }
    }
}

/// A score: its points (0..=100), its word (`WORDS`) and a sentence for every point taken off.
#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub points: u32,
    pub word: &'static str,
    /// full sentences, each ending with the points it took off ("(−10)")
    pub lines: Vec<String>,
}

impl Score {
    /// "92 · High quality" (`word` as given, so the app can translate it).
    pub fn headline(&self, word: &str) -> String {
        format!("{} · {word}", self.points)
    }
}

/// The word of a score.
pub fn word_of(points: u32) -> &'static str {
    match points {
        100.. => WORDS[0],
        80..=99 => WORDS[1],
        50..=79 => WORDS[2],
        _ => WORDS[3],
    }
}

/// "(−10)".
fn off(points: u32) -> String {
    format!("(−{points})")
}

/// The bits a sample of the song holds (None: lossy, or came so, or unknown); a float song as many as a
/// 32-bit float holds exactly (24).
fn song_precision(f: &Facts) -> Option<u32> {
    if f.lossy || f.smaller {
        None
    } else if f.song_float {
        Some(24)
    } else if f.song_bits > 0 {
        Some(f.song_bits)
    } else {
        None
    }
}

/// The bits a sample the device gets holds: 16, 24, 32, or 24 for 32-bit float.
fn out_precision(format: Format) -> u32 {
    match format {
        Format::I16 => 16,
        Format::I24 => 24,
        Format::I32 => 32,
        Format::F32 => 24,
    }
}

fn resampled(f: &Facts) -> bool {
    f.song_rate != 0 && f.out_rate != 0 && f.song_rate != f.out_rate
}

fn gain_applied(f: &Facts) -> Option<f64> {
    f.replaygain_db.filter(|db| db.abs() >= 0.005)
}

fn fewer_bits(f: &Facts) -> Option<(u32, u32)> {
    let song = song_precision(f)?;
    let out = out_precision(f.out_format);
    (out < song).then_some((out, song))
}

/// Whether the app itself changes the samples (so an integer device gets rounded ones).
pub fn samples_changed(f: &Facts) -> bool {
    resampled(f)
        || f.volume < 0.9995
        || gain_applied(f).is_some()
        || f.eq
        || f.dsp > 0
        || !f.vst.is_empty()
        || !f.addons.is_empty()
        || fewer_bits(f).is_some()
        || f.song_channels > f.out_channels.max(1)
}

/// "−6.48 dB" with a true minus sign, "2.10 dB" (no plus, so the number reads on its own).
fn db_text(db: f64) -> String {
    if db < 0.0 {
        format!("−{:.2} dB", db.abs())
    } else {
        format!("{db:.2} dB")
    }
}

/// The stages of `STAGES` that are on in `f` (None: none of them).
pub fn stages_of(f: &Facts) -> Option<&'static str> {
    let i = usize::from(f.eq) | usize::from(f.dsp > 0) << 1 | usize::from(!f.vst.is_empty()) << 2;
    (i > 0).then(|| STAGES[i - 1])
}

/// 2.28: what the equalizer, the DSP chain and the VST plugins take off the fidelity score,
/// from their DSP score without the add-ons (`dsp`): the points it takes off, scaled from its
/// most (90) to `PROCESSING_MAX`, and at least 1 when the sound changes measurably at all.
pub fn processing_points(dsp: &Score) -> u32 {
    let taken = 100u32.saturating_sub(dsp.points);
    if taken == 0 {
        return 0;
    }
    let most = (TONE_MAX + LEVEL_MAX + OTHER_MAX) as f64;
    ((taken as f64 * PROCESSING_MAX as f64 / most).round() as u32).clamp(1, PROCESSING_MAX)
}

/// The fidelity score of the path in `f`.  None while nothing plays or the songs play on a
/// network player (the rows then say `NOT_PLAYING` or `NETWORK`).
pub fn fidelity(f: &Facts) -> Option<Score> {
    if !f.playing || f.network {
        return None;
    }
    let mut lines: Vec<(u32, String)> = vec![];
    // the source
    if f.smaller {
        lines.push((SOURCE, format!("The song came in a smaller version (Opus, {} kbps), to save mobile data {}", crate::smaller::KBITS, off(SOURCE))));
    } else if f.lossy {
        let codec = if f.codec.trim().is_empty() { "lossy".to_string() } else { f.codec.trim().to_string() };
        lines.push((SOURCE, format!("The song is in a lossy format ({codec}) {}", off(SOURCE))));
    } else if f.verdict == Some(Verdict::FakeLossless) {
        lines.push((SOURCE, format!("The quality check found the song to be fake lossless {}", off(SOURCE))));
    } else if f.verdict == Some(Verdict::Fake) {
        lines.push((SOURCE, format!("The quality check found the song to be fake hi-res {}", off(SOURCE))));
    }
    if !f.exclusive {
        lines.push((MIXER, format!("The system mixes the sound (shared mode) {}", off(MIXER))));
    }
    if resampled(f) {
        lines.push((
            RESAMPLING,
            format!("Resampled from {} to {} {}", fmt_khz(f.song_rate), fmt_khz(f.out_rate), off(RESAMPLING)),
        ));
    }
    if f.song_channels > f.out_channels.max(1) {
        lines.push((
            CHANNELS,
            format!("The song's {} channels are mixed down to {} {}", f.song_channels, f.out_channels.max(1), off(CHANNELS)),
        ));
    }
    if let Some((out, song)) = fewer_bits(f) {
        let text = if f.out_format == Format::F32 {
            format!("The device gets 32-bit float samples, which hold fewer bits than the song's {song} {}", off(BITS))
        } else {
            format!("The device gets {out}-bit samples, fewer than the song's {song} bits {}", off(BITS))
        };
        lines.push((BITS, text));
    }
    if f.out_format != Format::F32 && samples_changed(f) {
        let bits = out_precision(f.out_format);
        let text = if f.dither.trim().eq_ignore_ascii_case("off") {
            format!("Changed samples are rounded to {bits} bits without dither {}", off(ROUNDING))
        } else {
            format!("Changed samples are rounded to {bits} bits with dither {}", off(ROUNDING))
        };
        lines.push((ROUNDING, text));
    }
    if f.volume < 0.9995 {
        let pct = (f.volume.max(0.0) * 100.0).round() as u32;
        lines.push((VOLUME, format!("The volume is turned down to {pct}% {}", off(VOLUME))));
    }
    if let Some(db) = gain_applied(f) {
        lines.push((REPLAYGAIN, format!("ReplayGain changes the level by {} {}", db_text(db), off(REPLAYGAIN))));
    }
    match (stages_of(f), &f.measured) {
        // 2.28: measured, they are taken off by how much they change the sound
        (Some(stages), Some(m)) => {
            let dsp = dsp_score(Some(m), &[]);
            let taken = processing_points(&dsp);
            let text = if taken == 0 {
                format!("The sound is not changed measurably by {stages} {}", off(0))
            } else {
                format!("The sound is changed by {stages}: their DSP score is {} {}", dsp.points, off(taken))
            };
            lines.push((taken, text));
        }
        _ => {
            if f.eq {
                lines.push((EQUALIZER, format!("The equalizer is on {}", off(EQUALIZER))));
            }
            if f.dsp == 1 {
                lines.push((DSP, format!("The DSP chain is on, with 1 effect {}", off(DSP))));
            } else if f.dsp > 1 {
                lines.push((DSP, format!("The DSP chain is on, with {} effects {}", f.dsp, off(DSP))));
            }
            if !f.vst.is_empty() {
                lines.push((VST, format!("VST plugins process the sound ({}) {}", f.vst.join(", "), off(VST))));
            }
        }
    }
    if !f.addons.is_empty() {
        lines.push((ADDONS, format!("Add-ons process the sound ({}) {}", f.addons.join(", "), off(ADDONS))));
    }
    let taken: u32 = lines.iter().map(|(p, _)| p).sum();
    let points = 100u32.saturating_sub(taken);
    Some(Score { points, word: word_of(points), lines: lines.into_iter().map(|(_, s)| s).collect() })
}

// ------------------------------------------------------------------- the DSP score ---
//
// How far the equalizer, the DSP chain and the VST plugins move the sound away from the file,
// measured (the user's choice of 2026-12-09, "Whatever makes it accurate"): the app runs
// `test_sound()` through the same stages the song playing goes through (the equalizer, then
// the DSP chain in FFmpeg, then fresh copies of the VST plugins), and `measure()` compares
// the result with the original, channel by channel:
//
// * the latency of the stages is found by cross-correlation and taken out first;
// * the linear part (what a filter does) is the coherent output (Welch: |Pxy|² / Pxx); its
//   power per third of an octave against the input's gives the tone change (how far the
//   highest band lies above the lowest) and the level change (the mean of the bands);
// * the rest (compression, echo longer than the analysis window, stereo changes, distortion)
//   is the output that is not coherent with the input, as a level below the whole output.
//
// The add-ons that process the sound (2.7) cannot be measured without being heard (they run
// once, in the song's own path), so they are named and taken off like a plugin (`ADDONS`).

/// The words of a DSP score: 100, 90 and above, 60 and above, below 60.
pub const DSP_WORDS: [&str; 4] = ["Untouched", "Slight", "Moderate", "Heavy"];
pub const MEASURING: &str = "Measuring…";
/// Points per dB of tone change (at most `TONE_MAX`) and of level change (at most `LEVEL_MAX`),
/// each from 0.5 dB, and per dB the other changes lie above `OTHER_FLOOR_DB` (at most
/// `OTHER_MAX`; equalizer presets measure 10 dB or more below it).
pub const TONE_PER_DB: f64 = 4.0;
pub const TONE_MAX: u32 = 50;
pub const LEVEL_PER_DB: f64 = 1.0;
pub const LEVEL_MAX: u32 = 10;
pub const OTHER_FLOOR_DB: f64 = -30.0;
pub const OTHER_MAX: u32 = 30;
/// The length of the test sound.
pub const TEST_SECONDS: f64 = 12.0;
/// The test sound's level (RMS, dBFS), leaving room for boosts.
pub const TEST_LEVEL_DB: f64 = -20.0;

/// What `measure()` found.
#[derive(Clone, Debug, PartialEq)]
pub struct Measured {
    /// the tone change in dB (the highest third-octave band above the lowest) and the centre
    /// (Hz) of the band furthest from their mean
    pub tone_db: f64,
    pub tone_hz: f64,
    /// the level change in dB (the mean of the bands)
    pub level_db: f64,
    /// the output that does not follow the input linearly, in dB below the whole output
    pub other_db: f64,
    /// the latency found, in frames
    pub latency: usize,
}

/// The word of a DSP score.
pub fn dsp_word_of(points: u32) -> &'static str {
    match points {
        100.. => DSP_WORDS[0],
        90..=99 => DSP_WORDS[1],
        60..=89 => DSP_WORDS[2],
        _ => DSP_WORDS[3],
    }
}

/// The test sound: `TEST_SECONDS` of pink noise at `rate`, interleaved stereo, the two
/// channels independent (so that a stage mixing them shows), at `TEST_LEVEL_DB`; the same
/// every time.
pub fn test_sound(rate: u32) -> Vec<f32> {
    let frames = (rate as f64 * TEST_SECONDS) as usize;
    let mut out = vec![0f32; frames * 2];
    for ch in 0..2 {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15 ^ (ch as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03);
        let mut white = move || {
            // xorshift64*, then a uniform number in −1..1
            seed ^= seed >> 12;
            seed ^= seed << 25;
            seed ^= seed >> 27;
            let v = seed.wrapping_mul(0x2545_F491_4F6C_DD1D);
            (v >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
        };
        // Paul Kellet's pink filter
        let (mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let mut pink = Vec::with_capacity(frames);
        for _ in 0..frames {
            let w = white();
            b0 = 0.99886 * b0 + w * 0.0555179;
            b1 = 0.99332 * b1 + w * 0.0750759;
            b2 = 0.96900 * b2 + w * 0.1538520;
            b3 = 0.86650 * b3 + w * 0.3104856;
            b4 = 0.55000 * b4 + w * 0.5329522;
            b5 = -0.7616 * b5 - w * 0.0168980;
            pink.push(b0 + b1 + b2 + b3 + b4 + b5 + b6 + w * 0.5362);
            b6 = w * 0.115926;
        }
        let rms = (pink.iter().map(|v| v * v).sum::<f64>() / frames.max(1) as f64).sqrt().max(1e-12);
        let gain = 10f64.powf(TEST_LEVEL_DB / 20.0) / rms;
        for (i, v) in pink.iter().enumerate() {
            out[i * 2 + ch] = (v * gain) as f32;
        }
    }
    out
}

/// The analysis window for `rate`: about 1.4 s (65,536 frames at 48 kHz), a power of two.
/// Long, so that the long responses of low bass filters fit in it: with 0.68 s a bass boost
/// left a difference at −35 dB that is no change of the sound.
fn window_len(rate: u32) -> usize {
    ((rate as f64 * 1.36) as usize).next_power_of_two().clamp(4096, 1 << 18)
}

/// The latency of `y` behind `x` (one channel), by cross-correlation over the first two
/// seconds, up to half a second.
fn latency_of(x: &[f64], y: &[f64], rate: u32) -> usize {
    use realfft::RealFftPlanner;
    let x = &x[..x.len().min(rate as usize * 2)];
    let y = &y[..y.len().min(rate as usize * 5 / 2)];
    let n = (x.len() + y.len()).next_power_of_two();
    let mut planner = RealFftPlanner::<f64>::new();
    let fwd = planner.plan_fft_forward(n);
    let inv = planner.plan_fft_inverse(n);
    let mut a = x.to_vec();
    a.resize(n, 0.0);
    let mut b = y.to_vec();
    b.resize(n, 0.0);
    let (mut fa, mut fb) = (fwd.make_output_vec(), fwd.make_output_vec());
    if fwd.process(&mut a, &mut fa).is_err() || fwd.process(&mut b, &mut fb).is_err() {
        return 0;
    }
    // r[k] = Σ x[i] y[i + k]
    let mut prod: Vec<_> = fa.iter().zip(&fb).map(|(p, q)| p.conj() * q).collect();
    prod[0].im = 0.0;
    if let Some(last) = prod.last_mut() {
        last.im = 0.0;
    }
    let mut r = inv.make_output_vec();
    if inv.process(&mut prod, &mut r).is_err() {
        return 0;
    }
    let max_lag = ((rate as usize) / 2).min(n / 2 - 1);
    (0..=max_lag).max_by(|&i, &j| r[i].abs().total_cmp(&r[j].abs())).unwrap_or(0)
}

/// Compare the processed `y` with the test sound `x` (both interleaved stereo at `rate`).
pub fn measure(x: &[f32], y: &[f32], rate: u32) -> Measured {
    use realfft::RealFftPlanner;
    let frames = (x.len() / 2).min(y.len() / 2);
    let chan = |v: &[f32], c: usize| -> Vec<f64> { (0..frames).map(|i| v[i * 2 + c] as f64).collect() };
    let n = window_len(rate);
    let hop = n / 2;
    let win: Vec<f64> = (0..n).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()).collect();
    let fft = RealFftPlanner::<f64>::new().plan_fft_forward(n);
    let bins = n / 2 + 1;
    let hz = |k: usize| k as f64 * rate as f64 / n as f64;
    let top = (rate as f64 * 0.45).min(20_000.0);
    // the thirds of an octave, 25 Hz up to the top
    let centres: Vec<f64> = (-16..=13).map(|i| 1000.0 * 2f64.powf(i as f64 / 3.0)).filter(|f| *f >= 25.0 && f * 2f64.powf(1.0 / 6.0) <= top).collect();
    let mut band_in = vec![0.0; centres.len()];
    let mut band_lin = vec![0.0; centres.len()];
    let (mut all_out, mut all_lin) = (0.0, 0.0);
    let mut latency = 0;
    for c in 0..2 {
        let xc = chan(x, c);
        let yc = chan(y, c);
        let lag = latency_of(&xc, &yc, rate).min(frames / 4);
        latency = latency.max(lag);
        let (xs, ys) = (&xc[..frames - lag], &yc[lag..]);
        let (mut pxx, mut pyy) = (vec![0.0; bins], vec![0.0; bins]);
        let mut pxy = vec![realfft::num_complex::Complex::new(0.0, 0.0); bins];
        let mut start = 0;
        while start + n <= xs.len() {
            let mut a: Vec<f64> = xs[start..start + n].iter().zip(&win).map(|(v, w)| v * w).collect();
            let mut b: Vec<f64> = ys[start..start + n].iter().zip(&win).map(|(v, w)| v * w).collect();
            let (mut fa, mut fb) = (fft.make_output_vec(), fft.make_output_vec());
            if fft.process(&mut a, &mut fa).is_err() || fft.process(&mut b, &mut fb).is_err() {
                break;
            }
            for k in 0..bins {
                pxx[k] += fa[k].norm_sqr();
                pyy[k] += fb[k].norm_sqr();
                pxy[k] += fa[k].conj() * fb[k];
            }
            start += hop;
        }
        for k in 1..bins {
            let f = hz(k);
            if !(20.0..=top).contains(&f) || pxx[k] <= 0.0 {
                continue;
            }
            let lin = (pxy[k].norm_sqr() / pxx[k]).min(pyy[k]);
            all_out += pyy[k];
            all_lin += lin;
            if let Some(b) = centres.iter().position(|c| f >= c / 2f64.powf(1.0 / 6.0) && f < c * 2f64.powf(1.0 / 6.0)) {
                band_in[b] += pxx[k];
                band_lin[b] += lin;
            }
        }
    }
    let db = |v: f64| 10.0 * v.max(1e-30).log10();
    let bands: Vec<(f64, f64)> =
        centres.iter().zip(band_in.iter().zip(&band_lin)).filter(|(_, (i, _))| **i > 0.0).map(|(c, (i, l))| (*c, db(l / i))).collect();
    let level_db = if bands.is_empty() { 0.0 } else { bands.iter().map(|(_, d)| d).sum::<f64>() / bands.len() as f64 };
    // the tone change: the spread of the bands (the highest band above the lowest), named by
    // the band furthest from their mean
    let hi = bands.iter().map(|(_, d)| *d).fold(f64::NEG_INFINITY, f64::max);
    let lo = bands.iter().map(|(_, d)| *d).fold(f64::INFINITY, f64::min);
    let tone_db = if bands.is_empty() { 0.0 } else { hi - lo };
    let tone_hz = bands.iter().max_by(|a, b| (a.1 - level_db).abs().total_cmp(&(b.1 - level_db).abs())).map(|b| b.0).unwrap_or(1000.0);
    let other_db = if all_out > 0.0 { db((all_out - all_lin).max(0.0) / all_out) } else { -100.0 };
    Measured { tone_db, tone_hz, level_db, other_db: other_db.max(-100.0), latency }
}

/// "63 Hz", "1.6 kHz", "12.5 kHz" for a third-octave band's centre.
fn band_text(hz: f64) -> String {
    const NOMINAL: [f64; 30] = [
        25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0, 800.0, 1000.0, 1250.0,
        1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0, 10000.0, 12500.0, 16000.0, 20000.0,
    ];
    let f = NOMINAL.iter().copied().min_by(|a, b| (a.ln() - hz.ln()).abs().total_cmp(&(b.ln() - hz.ln()).abs())).unwrap_or(hz);
    if f >= 1000.0 {
        format!("{} kHz", crate::pyfmt::g(f / 1000.0))
    } else {
        format!("{} Hz", crate::pyfmt::g(f))
    }
}

/// "−5.0 dB", "6.2 dB".
fn db1(db: f64) -> String {
    if db < -0.05 {
        format!("−{:.1} dB", db.abs())
    } else {
        format!("{:.1} dB", db.abs())
    }
}

/// The DSP score: `measured` None while none of the equalizer, the DSP chain and the VST
/// plugins is on; `addons` the add-ons that process the sound, named and taken off unmeasured.
pub fn dsp_score(measured: Option<&Measured>, addons: &[String]) -> Score {
    let mut lines: Vec<(u32, String)> = vec![];
    if let Some(m) = measured {
        // (below half a dB, a band's difference is within what the measurement itself varies)
        let tone = if m.tone_db >= 0.5 { ((m.tone_db * TONE_PER_DB).round() as u32).min(TONE_MAX) } else { 0 };
        if tone > 0 {
            lines.push((tone, format!("The tone changes by up to {}, around {} {}", db1(m.tone_db), band_text(m.tone_hz), off(tone))));
        }
        let level = if m.level_db.abs() >= 0.5 { ((m.level_db.abs() * LEVEL_PER_DB).round() as u32).min(LEVEL_MAX) } else { 0 };
        if level > 0 {
            let sign = if m.level_db < 0.0 { -m.level_db.abs() } else { m.level_db.abs() };
            lines.push((level, format!("The level changes by {} {}", db1(sign), off(level))));
        }
        let other = ((m.other_db - OTHER_FLOOR_DB).max(0.0).round() as u32).min(OTHER_MAX);
        if other > 0 {
            lines.push((
                other,
                format!("Compression, echo, stereo or other changes leave a difference at {} {}", db1(m.other_db), off(other)),
            ));
        }
    }
    if !addons.is_empty() {
        lines.push((
            ADDONS,
            format!("Add-ons process the sound ({}); they cannot be measured without being heard {}", addons.join(", "), off(ADDONS)),
        ));
    }
    let taken: u32 = lines.iter().map(|(p, _)| p).sum();
    let points = 100u32.saturating_sub(taken);
    Score { points, word: dsp_word_of(points), lines: lines.into_iter().map(|(_, s)| s).collect() }
}

/// Every fixed text the app shows from this module (for the translation checks).
pub const FIXED_MESSAGES: [&str; 8] = [
    NOT_PLAYING,
    NETWORK,
    MEASURING,
    "The DSP chain is on, with 1 effect (−10)",
    "The system mixes the sound (shared mode) (−10)",
    "The equalizer is on (−10)",
    "The quality check found the song to be fake lossless (−15)",
    "The quality check found the song to be fake hi-res (−15)",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn bit_perfect() -> Facts {
        Facts {
            playing: true,
            codec: "FLAC".into(),
            exclusive: true,
            song_rate: 96_000,
            out_rate: 96_000,
            song_bits: 24,
            out_format: Format::I32,
            ..Default::default()
        }
    }

    #[test]
    fn bit_perfect_playback_with_nothing_on_scores_100() {
        let s = fidelity(&bit_perfect()).unwrap();
        assert_eq!((s.points, s.word), (100, "Bit-perfect"));
        assert!(s.lines.is_empty());
        assert_eq!(s.headline(s.word), "100 · Bit-perfect");
        assert_eq!(fidelity(&Facts::default()), None, "nothing plays");
        assert_eq!(fidelity(&Facts { network: true, ..bit_perfect() }), None, "a network player's path is not known");
    }

    #[test]
    fn every_point_taken_off_is_named_with_its_weight() {
        let f = Facts {
            exclusive: false,
            out_rate: 48_000,
            out_format: Format::I16,
            dither: "TPDF".into(),
            volume: 0.4,
            replaygain_db: Some(-6.48),
            eq: true,
            dsp: 2,
            vst: vec!["Gain".into()],
            addons: vec!["Test Gain".into()],
            song_channels: 6,
            verdict: Some(Verdict::Fake),
            ..bit_perfect()
        };
        let s = fidelity(&f).unwrap();
        assert_eq!(
            s.lines,
            [
                "The quality check found the song to be fake hi-res (−15)",
                "The system mixes the sound (shared mode) (−10)",
                "Resampled from 96 kHz to 48 kHz (−10)",
                "The song's 6 channels are mixed down to 2 (−10)",
                "The device gets 16-bit samples, fewer than the song's 24 bits (−10)",
                "Changed samples are rounded to 16 bits with dither (−2)",
                "The volume is turned down to 40% (−3)",
                "ReplayGain changes the level by −6.48 dB (−3)",
                "The equalizer is on (−10)",
                "The DSP chain is on, with 2 effects (−10)",
                "VST plugins process the sound (Gain) (−10)",
                "Add-ons process the sound (Test Gain) (−10)",
            ]
        );
        assert_eq!((s.points, s.word), (0, "Heavily changed"), "never below 0");
    }

    #[test]
    fn the_usual_paths_score_as_expected() {
        // shared mode, float, the song's own rate, nothing on: only the mixer
        let shared = Facts { exclusive: false, out_format: Format::F32, ..bit_perfect() };
        let s = fidelity(&shared).unwrap();
        assert_eq!((s.points, s.word), (90, "High quality"));
        // a float device holds a 24-bit song: no bits lost, and nothing is rounded by the app
        assert_eq!(s.lines.len(), 1);
        // 16-bit device, a 16-bit song at the device's rate: unchanged, no rounding
        let cd = Facts { song_bits: 16, song_rate: 44_100, out_rate: 44_100, out_format: Format::I16, ..bit_perfect() };
        assert_eq!(fidelity(&cd).unwrap().points, 100);
        // ... but with the volume down, the changed samples are rounded too
        let quiet = Facts { volume: 0.5, dither: "Off".into(), ..cd.clone() };
        let s = fidelity(&quiet).unwrap();
        assert_eq!(s.points, 95);
        assert_eq!(s.lines, ["Changed samples are rounded to 16 bits without dither (−2)", "The volume is turned down to 50% (−3)"]);
        // a lossy song: the source; its bits are not compared
        let mp3 = Facts { lossy: true, codec: "MP3".into(), song_bits: 0, out_format: Format::I16, ..bit_perfect() };
        let s = fidelity(&mp3).unwrap();
        assert_eq!(s.lines, ["The song is in a lossy format (MP3) (−15)"]);
        assert_eq!((s.points, s.word), (85, "High quality"));
        // a float song on a float device; one effect; a ReplayGain of 0 changes nothing
        let one = Facts { song_float: true, song_bits: 32, out_format: Format::F32, dsp: 1, replaygain_db: Some(0.0), ..bit_perfect() };
        assert_eq!(fidelity(&one).unwrap().lines, ["The DSP chain is on, with 1 effect (−10)"]);
        // a 32-bit integer song on a float device
        let wide = Facts { song_bits: 32, out_format: Format::F32, ..bit_perfect() };
        assert_eq!(
            fidelity(&wide).unwrap().lines,
            ["The device gets 32-bit float samples, which hold fewer bits than the song's 32 (−10)"]
        );
        // a mono song on a stereo device is copied, not mixed
        assert_eq!(fidelity(&Facts { song_channels: 1, ..bit_perfect() }).unwrap().points, 100);
        // a fake lossless verdict
        assert_eq!(
            fidelity(&Facts { verdict: Some(Verdict::FakeLossless), ..bit_perfect() }).unwrap().lines,
            ["The quality check found the song to be fake lossless (−15)"]
        );
    }

    /// 2.28: measured, the equalizer, the DSP chain and the VST plugins are taken off by how
    /// much they change the sound (the user: "changing EQ doesn't change Fidelity score").
    #[test]
    fn measured_processing_is_taken_off_by_how_much_it_changes_the_sound() {
        let m = |tone_db: f64, level_db: f64, other_db: f64| Measured { tone_db, tone_hz: 63.0, level_db, other_db, latency: 0 };
        // (a float device: nothing is rounded)
        let eq = Facts { eq: true, out_format: Format::F32, ..bit_perfect() };
        // not measured yet: 10, as before
        assert_eq!(fidelity(&eq).unwrap().lines, ["The equalizer is on (−10)"]);
        // a gentle boost takes off less than a strong one, and both less than the most
        let gentle = fidelity(&Facts { measured: Some(m(3.0, 0.2, -60.0)), ..eq.clone() }).unwrap();
        assert_eq!(gentle.lines, ["The sound is changed by the equalizer: their DSP score is 88 (−4)"]);
        assert_eq!(gentle.points, 96);
        let strong = fidelity(&Facts { measured: Some(m(12.0, 3.0, -60.0)), ..eq.clone() }).unwrap();
        assert_eq!(strong.lines, ["The sound is changed by the equalizer: their DSP score is 49 (−17)"]);
        assert!(strong.points < gentle.points);
        // an equalizer that is on but flat changes nothing that can be measured
        let flat = fidelity(&Facts { measured: Some(m(0.1, 0.0, -90.0)), ..eq.clone() }).unwrap();
        assert_eq!(flat.lines, ["The sound is not changed measurably by the equalizer (−0)"]);
        assert_eq!(flat.points, 100);
        // the three together: named together, never more than PROCESSING_MAX
        let all = Facts { dsp: 2, vst: vec!["Gain".into()], measured: Some(m(40.0, 20.0, 0.0)), ..eq.clone() };
        let s = fidelity(&all).unwrap();
        assert_eq!(s.lines, ["The sound is changed by the equalizer, the DSP chain and the VST plugins: their DSP score is 10 (−30)"]);
        assert_eq!(s.points, 100 - PROCESSING_MAX);
        // a measurement without any of them on is ignored
        assert_eq!(fidelity(&Facts { measured: Some(m(12.0, 0.0, -60.0)), ..bit_perfect() }).unwrap().points, 100);
        // every combination has its words
        for (eq, dsp, vst) in [(true, 0, false), (false, 1, false), (true, 1, false), (false, 0, true), (true, 0, true), (false, 1, true), (true, 1, true)] {
            let f = Facts { eq, dsp, vst: if vst { vec!["X".into()] } else { vec![] }, ..bit_perfect() };
            assert!(STAGES.contains(&stages_of(&f).unwrap()));
        }
        assert_eq!(stages_of(&bit_perfect()), None);
    }

    #[test]
    fn words_follow_the_points() {
        assert_eq!([100, 99, 80, 79, 50, 49, 0].map(word_of), [WORDS[0], WORDS[1], WORDS[1], WORDS[2], WORDS[2], WORDS[3], WORDS[3]]);
    }
}
