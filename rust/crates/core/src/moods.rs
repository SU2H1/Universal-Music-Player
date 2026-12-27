//! Moods, tempo and key (2.4): each song of the library is analysed once, from its audio,
//! and gets a tempo (BPM), an energy (loudness), a brightness (spectral centroid) and a key
//! with its mode as `realhires/moods.py` does them (its docstring has the method and the
//! thresholds; vectors `python_moods.json`), and from these the labels Up-tempo / Mid-tempo
//! / Slow.  The mood among Happy, Sad, Chill and Intense, and Energetic / Calm, come since
//! `ANALYSER_VERSION` 2 from what a small network hears all through the song (`moodnet`,
//! `feeling()`): how pleasant and how lively people would call it.  The labels are
//! estimates.  Results are kept in the table `moods` of `library.sqlite` (`MoodStore`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use realfft::RealFftPlanner;

use crate::dsp::{hanning, median, moving_average_same};
use crate::json::{self, Obj, Style, Value};
use crate::moodnet;
use crate::musiclib::Track;

/// 2: the mood is what the network hears all through the song; 1 went by the key's mode and
/// the loudness of 90 seconds.
pub const ANALYSER_VERSION: i64 = 2;

// ---- the stretch that is analysed
pub const RATE: u32 = 22050;
pub const START_S: i64 = 30;
pub const LENGTH_S: i64 = 90;
pub const MIN_SECONDS: f64 = 1.0;
pub const SILENCE_DB: f64 = -60.0;

// ---- the mood
/// How many seconds of the song the network hears, spread evenly over it.
pub const HEARD: usize = 60;
/// Of a longer recording (a mix, an audiobook), the network hears this much of its middle.
pub const HEARD_WITHIN_S: i64 = 600;

// ---- tempo
pub const ONSET_FFT: usize = 1024;
pub const ONSET_HOP: usize = 256;
pub const FPS: f64 = RATE as f64 / ONSET_HOP as f64;
pub const LOG_GAIN: f64 = 1000.0;
pub const TREND_FRAMES: usize = 43;
pub const MIN_BPM: f64 = 50.0;
pub const MAX_BPM: f64 = 210.0;
pub const LAG_MIN: usize = 25;
pub const LAG_MAX: usize = 103;
pub const PRIOR_BPM: f64 = 120.0;
pub const PRIOR_OCTAVES: f64 = 1.0;
pub const MIN_PULSE: f64 = 0.05;
pub const FASTER_RATIO: f64 = 0.8;
pub const MULTIPLES: usize = 4;
pub const MULTIPLE_KEEP: f64 = 0.5;

// ---- key
pub const CHROMA_FFT: usize = 8192;
pub const CHROMA_HOP: usize = 4096;
pub const CHROMA_MIN_HZ: f64 = 65.0;
pub const CHROMA_MAX_HZ: f64 = 2100.0;
pub const MAJOR_PROFILE: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
pub const MINOR_PROFILE: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
pub const PITCH_NAMES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

// ---- labels
pub const UPTEMPO_BPM: i64 = 120;
pub const SLOW_BPM: i64 = 90;
pub const ENERGETIC_DB: f64 = -16.0;
pub const KEY_MARGIN: f64 = 0.05;
pub const BRIGHT_HZ: f64 = 1500.0;

pub const TEMPOS: [&str; 3] = ["Up-tempo", "Mid-tempo", "Slow"];
pub const ENERGIES: [&str; 2] = ["Energetic", "Calm"];
pub const MOODS: [&str; 4] = ["Happy", "Sad", "Chill", "Intense"];
pub const MODES: [&str; 2] = ["major", "minor"];

/// The song could not be decoded (the message says why).
#[derive(Clone, Debug, PartialEq)]
pub struct MoodError(pub String);

impl std::fmt::Display for MoodError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// What the analysis found in a song (labels empty for silence or very short audio).
#[derive(Clone, Debug, PartialEq)]
pub struct Mood {
    pub bpm: i64,
    /// dBFS (-200 for silence)
    pub energy: f64,
    /// Hz
    pub brightness: f64,
    /// one of `PITCH_NAMES`, "" when unknown
    pub key: String,
    /// "major" / "minor"
    pub mode: String,
    pub key_strength: f64,
    /// how pleasant (above 0) or dark (below) and how lively (above 0) or calm (below) the
    /// song sounds, about -1 to 1; None before `ANALYSER_VERSION` 2
    pub feeling: Option<(f64, f64)>,
    /// how the song sounds, to compare songs with each other (`moodnet::sound()`); empty
    /// before `ANALYSER_VERSION` 2
    pub sound: Vec<i8>,
    pub tempo: String,
    pub energy_label: String,
    pub mood: String,
    /// 2.6.1 (1bd): the other moods the song is in as the player shows it (the user's choices
    /// and what they teach; `mood` is the first), never stored; `with_choices()` sets it
    pub also: Vec<String>,
    /// how much audio was analysed
    pub seconds: f64,
    /// 2.6 (1am): who gave the song its mood as the player shows it: `BY_ANALYSIS`,
    /// `BY_YOU` (the user's choice) or `BY_LEARNING` (learned from the user's choices);
    /// never stored, `with_choices()` sets it
    pub by: &'static str,
}

impl Default for Mood {
    fn default() -> Self {
        Mood {
            bpm: 0,
            energy: -200.0,
            brightness: 0.0,
            key: String::new(),
            mode: String::new(),
            key_strength: 0.0,
            feeling: None,
            sound: vec![],
            tempo: String::new(),
            energy_label: String::new(),
            mood: String::new(),
            also: vec![],
            seconds: 0.0,
            by: BY_ANALYSIS,
        }
    }
}

impl Mood {
    /// "Happy · Up-tempo · 128 BPM" (English; the apps translate the parts).
    pub fn summary(&self) -> String {
        let bpm = if self.bpm > 0 { format!("{} BPM", self.bpm) } else { String::new() };
        let moods: Vec<&str> = self.moods().collect();
        moods.into_iter().chain([self.tempo.as_str(), bpm.as_str()]).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ")
    }

    /// Every mood the song is in as shown (2.6.1, 1bd): `mood`, then `also`.
    pub fn moods(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.mood.as_str()).filter(|m| !m.is_empty()).chain(self.also.iter().map(String::as_str))
    }

    /// Whether the song is in the mood `m` as shown (2.6.1, 1bd: one of several, maybe).
    pub fn in_mood(&self, m: &str) -> bool {
        !m.is_empty() && self.moods().any(|x| x == m)
    }
}

// ------------------------------------------------------------------ decoding ---

/// (start, length) in whole seconds of the part of a song that is analysed.
pub fn stretch(duration: f64) -> (i64, i64) {
    let d = if duration > 0.0 { duration as i64 } else { 0 };
    ((d - LENGTH_S).min(START_S).max(0), LENGTH_S)
}

/// The FFmpeg arguments (after the program) for the stretch: two channels of 32-bit
/// floats at RATE Hz, which `decode()` averages.
pub fn decode_args(path: &str, start: i64, length: i64) -> Vec<String> {
    let mut a: Vec<String> = ["-v", "error", "-nostdin", "-threads", "1"].iter().map(|s| s.to_string()).collect();
    if start > 0 {
        a.extend(["-ss".to_string(), start.to_string()]);
    }
    a.extend(["-i".to_string(), path.to_string()]);
    for s in ["-map", "0:a:0", "-vn", "-t"] {
        a.push(s.to_string());
    }
    a.push(length.to_string());
    for s in ["-ac", "2", "-ar"] {
        a.push(s.to_string());
    }
    a.push(RATE.to_string());
    for s in ["-f", "f32le", "-acodec", "pcm_f32le", "-"] {
        a.push(s.to_string());
    }
    a
}

#[cfg(not(windows))]
fn find_nice() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    std::env::split_paths(&path).map(|d| d.join("nice")).find(|p| p.is_file())
}

/// The decoding command, below normal priority: through `nice` on macOS and Linux,
/// in the below-normal priority class on Windows.
pub(crate) fn low_priority_command(args: &[String]) -> std::process::Command {
    let ffmpeg = crate::probe::tool("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = std::process::Command::new(ffmpeg);
        cmd.creation_flags(0x0800_0000 | 0x0000_4000); // CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
        cmd.args(args);
        cmd
    }
    #[cfg(not(windows))]
    {
        match find_nice() {
            Some(nice) => {
                let mut cmd = crate::probe::command(nice);
                cmd.args(["-n", "10"]).arg(ffmpeg).args(args);
                cmd
            }
            None => {
                let mut cmd = crate::probe::command(ffmpeg);
                cmd.args(args);
                cmd
            }
        }
    }
}

/// The mono samples of FFmpeg's two-channel f32le output: (left + right) / 2.
pub fn samples_of(data: &[u8]) -> Vec<f64> {
    data.chunks_exact(8)
        .map(|c| {
            let l = f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64;
            let r = f32::from_le_bytes([c[4], c[5], c[6], c[7]]) as f64;
            (l + r) * 0.5
        })
        .collect()
}

/// (start, length) in whole seconds of the part of a song the network hears.
pub fn heard_stretch(duration: f64) -> (i64, i64) {
    let d = if duration > 0.0 { duration as i64 } else { 0 };
    ((d - HEARD_WITHIN_S).max(0) / 2, HEARD_WITHIN_S)
}

/// The FFmpeg arguments for the network: mono at its rate.
fn heard_args(path: &str, start: i64, length: i64) -> Vec<String> {
    let mut a = decode_args(path, start, length);
    for (option, value) in [("-ac", "1".to_string()), ("-ar", moodnet::RATE.to_string())] {
        let at = a.iter().rposition(|x| x == option).expect("decode_args() names it");
        a[at + 1] = value;
    }
    a
}

/// The analysed stretch of a song as mono samples at RATE Hz.
pub fn decode(path: &str, duration: f64) -> Result<Vec<f64>, MoodError> {
    let (start, length) = stretch(duration);
    Ok(samples_of(&run_ffmpeg(&decode_args(path, start, length))?))
}

fn run_ffmpeg(args: &[String]) -> Result<Vec<u8>, MoodError> {
    let out = low_priority_command(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| MoodError(format!("FFmpeg could not be started: {e}")))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let code = out.status.code().map(|c| format!("exit code {c}")).unwrap_or_else(|| "killed".into());
        return Err(MoodError(format!("The song could not be decoded: {}", if msg.is_empty() { code } else { msg })));
    }
    Ok(out.stdout)
}

// ------------------------------------------------------------------ analysis ---

/// Calls `each` with the magnitude spectrum of every frame of x (frame i starts at
/// i * hop; no padding).
fn spectra(x: &[f64], nfft: usize, hop: usize, window: &[f64], mut each: impl FnMut(&[f64])) {
    if x.len() < nfft {
        return;
    }
    let count = 1 + (x.len() - nfft) / hop;
    let fft = RealFftPlanner::<f64>::new().plan_fft_forward(nfft);
    let mut input = fft.make_input_vec();
    let mut output = fft.make_output_vec();
    let mut mag = vec![0.0; nfft / 2 + 1];
    for i in 0..count {
        let frame = &x[i * hop..i * hop + nfft];
        for ((d, s), w) in input.iter_mut().zip(frame).zip(window) {
            *d = s * w;
        }
        let _ = fft.process(&mut input, &mut output);
        for (m, z) in mag.iter_mut().zip(&output) {
            *m = z.norm();
        }
        each(&mag);
    }
}

/// (onset envelope, average power spectrum) of the onset frames (Python `onset_envelope`).
pub fn onset_envelope(x: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let w = hanning(ONSET_FFT);
    let scale = 2.0 / w.iter().sum::<f64>();
    let bins = ONSET_FFT / 2 + 1;
    let mut power = vec![0.0; bins];
    let mut prev: Option<Vec<f64>> = None;
    let mut env = Vec::new();
    let mut n = 0usize;
    spectra(x, ONSET_FFT, ONSET_HOP, &w, |mag| {
        let mut comp = vec![0.0; bins];
        for ((c, p), m) in comp.iter_mut().zip(power.iter_mut()).zip(mag) {
            let m = m * scale;
            *p += m * m;
            *c = (LOG_GAIN * m).ln_1p();
        }
        n += 1;
        if let Some(pr) = &prev {
            env.push(comp.iter().zip(pr).map(|(c, p)| (c - p).max(0.0)).sum());
        }
        prev = Some(comp);
    });
    if env.len() >= TREND_FRAMES {
        let trend = moving_average_same(&env, TREND_FRAMES);
        for (e, t) in env.iter_mut().zip(&trend) {
            *e = (*e - t).max(0.0);
        }
    }
    let n = n.max(1) as f64;
    (env, power.into_iter().map(|p| p / n).collect())
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// r[l] = Σ env[t]·env[t+l] / Σ env² for l = 0..max_lag (0 beyond the envelope).
pub fn autocorrelation(env: &[f64], max_lag: usize) -> Vec<f64> {
    let mut r = vec![0.0; max_lag + 1];
    let e0 = dot(env, env);
    if e0 <= 0.0 || env.is_empty() {
        return r;
    }
    for lag in 0..=max_lag.min(env.len() - 1) {
        r[lag] = dot(&env[..env.len() - lag], &env[lag..]) / e0;
    }
    r
}

/// The tempo prior's weight for a lag (in onset frames).
pub fn prior(lag: f64) -> f64 {
    let bpm = 60.0 * FPS / lag;
    (-0.5 * ((bpm / PRIOR_BPM).log2() / PRIOR_OCTAVES).powi(2)).exp()
}

fn is_peak(r: &[f64], lag: usize) -> bool {
    lag > 0 && lag + 1 < r.len() && r[lag] > 0.0 && r[lag] >= r[lag - 1] && r[lag] >= r[lag + 1]
}

fn parabola(r: &[f64], lag: usize) -> f64 {
    let (a, b, c) = (r[lag - 1], r[lag], r[lag + 1]);
    let den = a - 2.0 * b + c;
    if den >= 0.0 {
        return lag as f64;
    }
    lag as f64 + (0.5 * (a - c) / den).clamp(-0.5, 0.5)
}

fn peak_near(r: &[f64], centre: f64) -> usize {
    let c = (centre + 0.5).floor() as i64;
    let mut best = 0usize;
    for lag in [c - 1, c, c + 1] {
        if lag <= 0 {
            continue;
        }
        let lag = lag as usize;
        if is_peak(r, lag) && (best == 0 || r[lag] > r[best]) {
            best = lag;
        }
    }
    best
}

/// The tempo in BPM, not rounded (0 when the envelope shows no beat).
pub fn tempo(env: &[f64]) -> f64 {
    let (lo, hi) = (LAG_MIN, LAG_MAX);
    let r = autocorrelation(env, MULTIPLES * hi + 2);
    let (mut best, mut score) = (0usize, 0.0f64);
    for lag in lo..=hi {
        if is_peak(&r, lag) {
            let s = r[lag] * prior(lag as f64);
            if s > score {
                best = lag;
                score = s;
            }
        }
    }
    if best == 0 || r[best] - median(&r[lo..=hi]) < MIN_PULSE {
        return 0.0;
    }
    loop {
        let half = peak_near(&r, best as f64 / 2.0);
        if half == 0 || half < lo || r[half] < FASTER_RATIO * r[best] {
            break;
        }
        best = half;
    }
    let p = parabola(&r, best);
    let (mut lags, mut ks) = (p, 1.0);
    for k in 2..=MULTIPLES {
        let q = peak_near(&r, k as f64 * p);
        if q != 0 && r[q] >= MULTIPLE_KEEP * r[best] {
            lags += parabola(&r, q);
            ks += k as f64;
        }
    }
    60.0 * FPS / (lags / ks)
}

/// The pitch class (0 = C) of every bin of a CHROMA_FFT spectrum, -1 outside the range.
pub fn chroma_bins() -> Vec<i64> {
    (0..=CHROMA_FFT / 2)
        .map(|k| {
            let f = k as f64 * (RATE as f64 / CHROMA_FFT as f64);
            if (CHROMA_MIN_HZ..=CHROMA_MAX_HZ).contains(&f) {
                let midi = 69.0 + 12.0 * (f / 440.0).log2();
                ((midi + 0.5).floor() as i64).rem_euclid(12)
            } else {
                -1
            }
        })
        .collect()
}

/// The 12 pitch-class sums of the average magnitude spectrum of CHROMA_FFT frames.
pub fn chroma(x: &[f64]) -> [f64; 12] {
    let padded;
    let x = if x.len() < CHROMA_FFT {
        let mut v = x.to_vec();
        v.resize(CHROMA_FFT, 0.0);
        padded = v;
        &padded[..]
    } else {
        x
    };
    let mut total = vec![0.0; CHROMA_FFT / 2 + 1];
    let mut n = 0usize;
    spectra(x, CHROMA_FFT, CHROMA_HOP, &hanning(CHROMA_FFT), |mag| {
        for (t, m) in total.iter_mut().zip(mag) {
            *t += m;
        }
        n += 1;
    });
    let n = n.max(1) as f64;
    let bins = chroma_bins();
    let mut c = [0.0; 12];
    for (pc, slot) in c.iter_mut().enumerate() {
        *slot = total.iter().zip(&bins).filter(|(_, b)| **b == pc as i64).map(|(t, _)| t / n).sum();
    }
    c
}

/// Pearson's correlation of two vectors (0 when one of them is flat).
pub fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let ma = a.iter().sum::<f64>() / a.len() as f64;
    let mb = b.iter().sum::<f64>() / b.len() as f64;
    let a: Vec<f64> = a.iter().map(|x| x - ma).collect();
    let b: Vec<f64> = b.iter().map(|x| x - mb).collect();
    let den = (dot(&a, &a) * dot(&b, &b)).sqrt();
    if den > 0.0 {
        dot(&a, &b) / den
    } else {
        0.0
    }
}

/// (pitch class of the tonic, "major"/"minor", strength) of a chroma vector.
pub fn key_of(c: &[f64]) -> (usize, &'static str, f64) {
    let mut best = [(-2.0f64, 0usize); 2];
    for (m, profile) in [MAJOR_PROFILE, MINOR_PROFILE].iter().enumerate() {
        for k in 0..12 {
            let rotated: Vec<f64> = (0..12).map(|pc| profile[(pc + 12 - k) % 12]).collect();
            let r = correlation(c, &rotated);
            if r > best[m].0 {
                best[m] = (r, k);
            }
        }
    }
    let ((rmaj, kmaj), (rmin, kmin)) = (best[0], best[1]);
    if rmaj >= rmin {
        (kmaj, "major", rmaj - rmin)
    } else {
        (kmin, "minor", rmin - rmaj)
    }
}

pub fn tempo_label(bpm: i64) -> &'static str {
    if bpm <= 0 {
        ""
    } else if bpm >= UPTEMPO_BPM {
        "Up-tempo"
    } else if bpm < SLOW_BPM {
        "Slow"
    } else {
        "Mid-tempo"
    }
}

pub fn energy_label(energy_db: f64) -> &'static str {
    if energy_db >= ENERGETIC_DB {
        "Energetic"
    } else {
        "Calm"
    }
}

/// Happy, Sad, Chill or Intense (Python `mood_label`).
pub fn mood_label(mode: &str, key_strength: f64, brightness: f64, tempo: &str, energy: &str) -> &'static str {
    let positive = if key_strength >= KEY_MARGIN && !mode.is_empty() { mode == "major" } else { brightness >= BRIGHT_HZ };
    let arousal = i32::from(energy == "Energetic") + i32::from(tempo == "Up-tempo") - i32::from(tempo == "Slow");
    match (positive, arousal >= 1) {
        (true, true) => "Happy",
        (true, false) => "Chill",
        (false, true) => "Intense",
        (false, false) => "Sad",
    }
}

/// The mood of mono samples at RATE Hz (full scale ±1).
pub fn analyse_samples(x: &[f64]) -> Mood {
    let seconds = x.len() as f64 / RATE as f64;
    let ms = if x.is_empty() { 0.0 } else { dot(x, x) / x.len() as f64 };
    let energy = 10.0 * ms.max(1e-20).log10();
    let mut out = Mood { energy, seconds, ..Default::default() };
    if seconds < MIN_SECONDS || x.len() < ONSET_FFT || energy < SILENCE_DB {
        return out;
    }
    let (env, power) = onset_envelope(x);
    let total: f64 = power.iter().sum();
    let weighted: f64 = power.iter().enumerate().map(|(k, p)| k as f64 * (RATE as f64 / ONSET_FFT as f64) * p).sum();
    out.brightness = if total > 0.0 { weighted / total } else { 0.0 };
    out.bpm = (tempo(&env) + 0.5).floor() as i64;
    let (pc, mode, strength) = key_of(&chroma(x));
    out.key = PITCH_NAMES[pc].to_string();
    out.mode = mode.to_string();
    out.key_strength = strength;
    out.tempo = tempo_label(out.bpm).to_string();
    out.energy_label = energy_label(energy).to_string();
    out.mood = mood_label(mode, strength, out.brightness, &out.tempo, &out.energy_label).to_string();
    out
}

/// The mood of a song that feels like this: how pleasant and how lively it is.
pub fn mood_of_feeling((pleasant, lively): (f64, f64)) -> &'static str {
    match (pleasant >= 0.0, lively >= 0.0) {
        (true, true) => "Happy",
        (true, false) => "Chill",
        (false, true) => "Intense",
        (false, false) => "Sad",
    }
}

/// Decode one song, measure it (`analyse_samples()`) and let the network hear it
/// (`moodnet::describe()`; empty for a silent or very short song).
pub fn hear_file(path: &str, duration: f64) -> Result<(Mood, Vec<f64>), MoodError> {
    let m = analyse_samples(&decode(path, duration)?);
    if m.mood.is_empty() {
        return Ok((m, vec![]));
    }
    let (start, length) = heard_stretch(duration);
    let bytes = run_ffmpeg(&heard_args(path, start, length))?;
    let x: Vec<f32> = bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let heard = moodnet::describe(&moodnet::listen(&x, HEARD), &m);
    Ok((m, heard))
}

/// Decode and analyse one song.
pub fn analyse_file(path: &str, duration: f64) -> Result<Mood, MoodError> {
    let (mut m, heard) = hear_file(path, duration)?;
    if let Some(f) = moodnet::feeling(&heard) {
        m.mood = mood_of_feeling(f).to_string();
        m.energy_label = ENERGIES[usize::from(f.1 < 0.0)].to_string();
        m.feeling = Some(f);
        m.sound = moodnet::sound(&heard);
    }
    Ok(m)
}

/// "A minor", "Eb major" ("" when unknown; the apps translate it).
pub fn key_name(key: &str, mode: &str) -> String {
    if !key.is_empty() && MODES.contains(&mode) {
        format!("{key} {mode}")
    } else {
        String::new()
    }
}

// ----------------------------------------------------------------- the table ---

const TABLE: &str = "CREATE TABLE IF NOT EXISTS moods (path TEXT PRIMARY KEY, size INTEGER, mtime_ns INTEGER, bpm INTEGER, \
                     energy REAL, brightness REAL, key TEXT, mode TEXT, labels TEXT, version INTEGER)";

/// The labels as the table keeps them (Python `labels_text`), with the feeling and
/// the sound (two hexadecimal digits a number): a column of its own would break the Python version's inserts.
pub fn labels_text(m: &Mood) -> String {
    let mut v = Obj::new().put("tempo", m.tempo.as_str()).put("energy", m.energy_label.as_str()).put("mood", m.mood.as_str());
    if let Some((pleasant, lively)) = m.feeling {
        v = v.put("pleasant", pleasant).put("lively", lively);
    }
    if !m.sound.is_empty() {
        v = v.put("sound", m.sound.iter().map(|b| format!("{:02x}", *b as u8)).collect::<String>());
    }
    json::dumps(&v.build(), Style { indent: None, compact: false, ensure_ascii: false, sort_keys: true })
}

/// The numbers of a sound as `labels_text()` wrote them; empty for anything else.
fn sound_of(text: &str) -> Vec<i8> {
    let read: Option<Vec<i8>> = (0..moodnet::SOUND).map(|i| text.get(2 * i..2 * i + 2).and_then(|t| u8::from_str_radix(t, 16).ok()).map(|b| b as i8)).collect();
    read.filter(|_| text.len() == 2 * moodnet::SOUND).unwrap_or_default()
}

fn pick(labels: &Option<Value>, name: &str, allowed: &[&str]) -> String {
    labels
        .as_ref()
        .and_then(|v| v.get(name))
        .and_then(Value::as_str)
        .filter(|s| allowed.contains(s))
        .unwrap_or("")
        .to_string()
}

fn mood_of_row(bpm: Option<i64>, energy: Option<f64>, brightness: Option<f64>, key: Option<String>, mode: Option<String>, labels: Option<String>) -> Mood {
    let lab = labels.and_then(|t| json::parse(&t).ok()).filter(|v| v.as_object().is_some());
    let key = key.unwrap_or_default();
    let mode = mode.unwrap_or_default();
    let felt = |name: &str| lab.as_ref().and_then(|v| v.get(name)).and_then(Value::as_f64);
    Mood {
        bpm: bpm.unwrap_or(0),
        energy: energy.unwrap_or(0.0),
        brightness: brightness.unwrap_or(0.0),
        key: if PITCH_NAMES.contains(&key.as_str()) { key } else { String::new() },
        mode: if MODES.contains(&mode.as_str()) { mode } else { String::new() },
        key_strength: 0.0,
        feeling: felt("pleasant").zip(felt("lively")),
        sound: lab.as_ref().and_then(|v| v.get("sound")).and_then(Value::as_str).map(sound_of).unwrap_or_default(),
        tempo: pick(&lab, "tempo", &TEMPOS),
        energy_label: pick(&lab, "energy", &ENERGIES),
        mood: pick(&lab, "mood", &MOODS),
        also: vec![],
        seconds: 0.0,
        by: BY_ANALYSIS,
    }
}

/// The table `moods` of library.sqlite: one row per analysed song.  One per thread.
pub struct MoodStore {
    db: rusqlite::Connection,
}

impl MoodStore {
    pub fn open(path: Option<&Path>) -> rusqlite::Result<MoodStore> {
        let path = path.map(Path::to_path_buf).unwrap_or_else(crate::musiclib::default_path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let db = rusqlite::Connection::open(&path)?;
        db.busy_timeout(Duration::from_secs(30))?;
        db.execute(TABLE, [])?;
        Ok(MoodStore { db })
    }

    pub fn put(&self, path: &str, size: i64, mtime_ns: i64, m: &Mood) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO moods VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![path, size, mtime_ns, m.bpm, m.energy, m.brightness, m.key, m.mode, labels_text(m), ANALYSER_VERSION],
        )?;
        Ok(())
    }

    pub fn get(&self, path: &str) -> Option<Mood> {
        self.db
            .query_row("SELECT bpm, energy, brightness, key, mode, labels FROM moods WHERE path = ?", [path], |r| {
                Ok(mood_of_row(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
            })
            .ok()
    }

    /// Every analysed song (also those of an older analyser, until analysed again).
    pub fn all(&self) -> HashMap<String, Mood> {
        let mut out = HashMap::new();
        if let Ok(mut st) = self.db.prepare("SELECT path, bpm, energy, brightness, key, mode, labels FROM moods") {
            if let Ok(rows) = st.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, mood_of_row(r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
            }) {
                for (p, m) in rows.flatten() {
                    out.insert(p, m);
                }
            }
        }
        out
    }

    /// The tracks not analysed yet, changed since, or analysed by an older
    /// ANALYSER_VERSION, in the order given.  A newer one (another computer's app, through
    /// the library folder's analysis.json) is as good.
    pub fn todo(&self, tracks: &[Track]) -> Vec<Track> {
        let mut known: HashMap<String, (i64, i64, i64)> = HashMap::new();
        if let Ok(mut st) = self.db.prepare("SELECT path, size, mtime_ns, version FROM moods") {
            if let Ok(rows) = st.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, (r.get::<_, Option<i64>>(1)?.unwrap_or(-1), r.get::<_, Option<i64>>(2)?.unwrap_or(-1), r.get::<_, Option<i64>>(3)?.unwrap_or(0))))
            }) {
                for (p, k) in rows.flatten() {
                    known.insert(p, k);
                }
            }
        }
        let done = |t: &Track| known.get(&t.path).is_some_and(|(size, mtime, version)| (*size, *mtime) == (t.size, t.mtime_ns) && *version >= ANALYSER_VERSION);
        tracks.iter().filter(|t| !done(t)).cloned().collect()
    }

    /// Whether the song is analysed as its file is now: what `todo()` leaves out, asked again
    /// for one song.
    pub fn is_done(&self, t: &Track) -> bool {
        self.db
            .prepare_cached("SELECT 1 FROM moods WHERE path = ?1 AND size = ?2 AND mtime_ns = ?3 AND version >= ?4")
            .and_then(|mut st| st.exists(rusqlite::params![t.path, t.size, t.mtime_ns, ANALYSER_VERSION]))
            .unwrap_or(false)
    }

    /// Why the songs of `todo()` are analysed, for the log (2.50.3: the user's reports of a
    /// library analysed again could only be explained by guessing).
    fn why(&self, todo: &[Track]) -> String {
        let (mut older, mut changed) = (0, 0);
        if let Ok(mut st) = self.db.prepare("SELECT version FROM moods WHERE path = ?1") {
            for t in todo {
                match st.query_row([&t.path], |r| r.get::<_, Option<i64>>(0)) {
                    Ok(v) if v.unwrap_or(0) < ANALYSER_VERSION => older += 1,
                    Ok(_) => changed += 1,
                    Err(_) => {}
                }
            }
        }
        format!("{} not analysed before, {older} by an older version of the analysis, {changed} whose file changed", todo.len() - older - changed)
    }

    pub fn forget(&self) -> usize {
        self.db.execute("DELETE FROM moods", []).unwrap_or(0)
    }
}

// --------------------------------------------------------- the background job ---

/// Between two songs, so the analysis stays in the background.
pub const PAUSE: Duration = Duration::from_millis(50);

/// Analyse the tracks that need it, one at a time, saving each result at once;
/// `progress(done, total, path, mood)` after each song (mood None when it could not
/// be decoded: it is tried again next time; and for a song whose result came in from another
/// computer since the start, which is not analysed again).  Returns (analysed, failed).
pub fn run_analysis(
    tracks: &[Track],
    store: &MoodStore,
    stop: Option<&AtomicBool>,
    progress: &mut dyn FnMut(usize, usize, &str, Option<&Mood>),
    pause: Duration,
    analyse: &dyn Fn(&str, f64) -> Result<Mood, MoodError>,
) -> (usize, usize) {
    let todo = store.todo(tracks);
    let (mut done, mut failed) = (0, 0);
    let stopped = || stop.is_some_and(|s| s.load(Ordering::Relaxed));
    if !todo.is_empty() {
        crate::applog::info("moods", &format!("Analysing the moods of {} of {} songs: {}.", todo.len(), tracks.len(), store.why(&todo)));
    }
    for (i, t) in todo.iter().enumerate() {
        if stopped() {
            break;
        }
        // 2.50.3: another computer's analysis may have been taken in since (`librarydata`)
        if store.is_done(t) {
            progress(i + 1, todo.len(), &t.path, None);
            continue;
        }
        let m = match analyse(&t.path, t.duration.max(0.0)) {
            Ok(m) => Some(m),
            Err(e) => {
                crate::applog::error("moods", &format!("{} could not be analysed: {e}", t.path)); // 2.6 (12)
                None
            }
        };
        match &m {
            Some(m) if store.put(&t.path, t.size, t.mtime_ns, m).is_ok() => done += 1,
            _ => failed += 1,
        }
        progress(i + 1, todo.len(), &t.path, m.as_ref());
        if !pause.is_zero() && !stopped() {
            std::thread::sleep(pause);
        }
    }
    (done, failed)
}

// ------------------------------------------------------------------ the pages ---

/// The cards of the Moods page, in their order: (kind, label).
pub const CARDS: [(&str, &str); 7] = [
    ("mood", "Happy"),
    ("mood", "Sad"),
    ("mood", "Chill"),
    ("mood", "Intense"),
    ("tempo", "Up-tempo"),
    ("tempo", "Mid-tempo"),
    ("tempo", "Slow"),
];

/// What each card says under its name (English; the apps translate it).
pub fn card_note(label: &str) -> &'static str {
    match label {
        "Happy" => "Cheerful and lively",
        "Sad" => "Sad or gloomy, calm",
        "Chill" => "Pleasant and calm",
        "Intense" => "Dark or tense, lively",
        "Up-tempo" => "120 BPM and faster",
        "Mid-tempo" => "90 to 119 BPM",
        "Slow" => "Slower than 90 BPM",
        _ => "",
    }
}

pub const ESTIMATE_NOTE: &str =
    "Moods, tempo and key are estimated from the audio on this computer, so they are a guess, not a fact about the song.";

pub fn label_of<'a>(kind: &str, m: Option<&'a Mood>) -> &'a str {
    match (kind, m) {
        ("mood", Some(m)) => &m.mood,
        ("tempo", Some(m)) => &m.tempo,
        ("energy", Some(m)) => &m.energy_label,
        _ => "",
    }
}

/// Whether a song has the card's label: its tempo, or one of its moods (2.6.1, 1bd: a song
/// can be in several).
pub fn has_label(kind: &str, m: Option<&Mood>, label: &str) -> bool {
    match (kind, m) {
        ("mood", Some(m)) => m.in_mood(label),
        _ => !label.is_empty() && label_of(kind, m) == label,
    }
}

/// The paths of the songs of a card, sorted as All Songs is (title, artist, path).
pub fn card_songs(kind: &str, label: &str, tracks: &[Track], moods: &HashMap<String, Mood>) -> Vec<String> {
    if label.is_empty() {
        return vec![];
    }
    let mut hits: Vec<Track> = tracks.iter().filter(|t| has_label(kind, moods.get(&t.path), label)).cloned().collect();
    crate::musiclib::sort_songs(&mut hits);
    hits.into_iter().map(|t| t.path).collect()
}

/// The number of songs of every card (0 included), in CARDS order.
pub fn card_counts(tracks: &[Track], moods: &HashMap<String, Mood>) -> Vec<(&'static str, usize)> {
    let mut out: Vec<(&'static str, usize)> = CARDS.iter().map(|(_, l)| (*l, 0)).collect();
    for t in tracks {
        if let Some(m) = moods.get(&t.path) {
            // 2.6.1 (1bd): a song in several moods counts on each of their cards
            for ((kind, label), slot) in CARDS.iter().zip(out.iter_mut()) {
                slot.1 += usize::from(has_label(kind, Some(m), label));
            }
        }
    }
    out
}

/// The number of songs of each of the user's own moods (0 included), in their order.
pub fn own_counts(tracks: &[Track], moods: &HashMap<String, Mood>, own: &[OwnMood]) -> Vec<usize> {
    if own.is_empty() {
        return vec![];
    }
    let shown: Vec<&Mood> = tracks.iter().filter_map(|t| moods.get(&t.path)).collect();
    own.iter().map(|o| shown.iter().filter(|m| m.in_mood(&o.name)).count()).collect()
}

pub fn analysed_count(tracks: &[Track], moods: &HashMap<String, Mood>) -> usize {
    tracks.iter().filter(|t| moods.contains_key(&t.path)).count()
}

/// The name Create Playlist gives a card's songs ("Sad songs"; translated by the apps).
pub fn playlist_name(label: &str) -> String {
    format!("{label} songs")
}

/// The BPM column: "128", or "" when not analysed or without a beat.
pub fn bpm_text(m: Option<&Mood>) -> String {
    match m {
        Some(m) if m.bpm > 0 => m.bpm.to_string(),
        _ => String::new(),
    }
}

pub fn sort_bpm(m: Option<&Mood>) -> i64 {
    m.map_or(-1, |m| m.bpm)
}

// ---------------------------------------------- the user's moods (2.6, 1am) ---

/// Who gave a song its mood (`Mood::by`): the analysis, the user, or the analysis
/// learning from the user's choices.
pub const BY_ANALYSIS: &str = "";
pub const BY_YOU: &str = "you";
pub const BY_LEARNING: &str = "learned";

/// The prefix of a song taken out of a mood in the user's choices ("not:Sad").
pub const NOT: &str = "not:";

/// The prefix of what a song the user edited keeps ("keep:Sad", "keep:not:Happy"): how the
/// moods the user did not touch stood at that moment (2.43).  They stay so, but only what
/// the user chose teaches the analysis about other songs.
pub const KEEP: &str = "keep:";

/// (mood, whether the song is in it, whether it is only kept) of a cleaned choice.
pub fn said(choice: &str) -> (&str, bool, bool) {
    let (c, kept) = choice.strip_prefix(KEEP).map_or((choice, false), |c| (c, true));
    c.strip_prefix(NOT).map_or((c, true, kept), |m| (m, false, kept))
}

/// The learning: how many of the user's choices nearest to a song count, how far away
/// one may be (in `features()` units: 1 is a clear difference in tempo, loudness or
/// brightness), and how much the analysis's own mood weighs against them (one choice
/// closer than a quarter of the radius outweighs it, or two at half of it).
pub const LEARN_NEIGHBOURS: usize = 7;
pub const LEARN_RADIUS: f64 = 1.0;
pub const LEARN_PRIOR: f64 = 0.75;

/// A mood of the user's own (2.44, "own_moods" in player.json): its name, and whether the
/// app adds songs that sound like the ones the user put into it (`own_mood_fits()`) or only
/// the user's songs are in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnMood {
    pub name: String,
    pub auto: bool,
}

/// How many songs the user must have put into an own mood before the app adds others, and
/// how alike a song must sound to the nearest that many of them on average (1: the same
/// sound, 0: nothing in common).  Measured on what people wrote about songs (the spec's
/// "Moods of your own"): from three examples the songs added fit nearly four times as often
/// as chance, from twelve more than twice as often, and a smaller number adds many more
/// songs that fit less.
pub const OWN_MOOD_SONGS: usize = 3;
pub const OWN_MOOD_ALIKE: f64 = 0.6;

/// The longest name of an own mood, in characters.
pub const OWN_MOOD_NAME: usize = 40;

/// The name of an own mood as it is kept (spaces tidied), or why it cannot be one (English;
/// the apps translate it): `own` are the names taken.
pub fn own_mood_name(name: &str, own: &[OwnMood]) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let low = name.to_lowercase();
    if name.is_empty() {
        return Err("Type a name for the mood.".into());
    }
    if name.chars().count() > OWN_MOOD_NAME {
        return Err(format!("The name can have at most {OWN_MOOD_NAME} characters."));
    }
    // (a custom tab lists a song's moods with semicolons between them)
    if name.contains(';') || low.starts_with(NOT) || low.starts_with(KEEP) {
        return Err("The name of a mood cannot contain a semicolon or start with “not:” or “keep:”.".into());
    }
    if MOODS.iter().map(|m| m.to_lowercase()).chain(own.iter().map(|o| o.name.to_lowercase())).any(|n| n == low) {
        return Err(format!("There is already a mood called “{name}”."));
    }
    Ok(name)
}

/// A user's choice as player.json keeps it: one of `MOODS` or of the user's own (the song
/// was put into that mood) or "not:" and one of them (taken out of it), or either after
/// "keep:"; "" for anything else.
pub fn clean_choice(choice: &str, own: &[OwnMood]) -> String {
    let mood = said(choice).0;
    if MOODS.contains(&mood) || own.iter().any(|o| o.name == mood) {
        choice.to_string()
    } else {
        String::new()
    }
}

/// A song's choices as player.json keeps them (2.6.1, 1bd: a song can be put into several
/// moods): each `clean_choice()`, in order, one per mood (a later choice about a mood
/// replaces an earlier one), the refused ones left out.
pub fn clean_choices<'a>(choices: impl IntoIterator<Item = &'a str>, own: &[OwnMood]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for c in choices {
        let c = clean_choice(c, own);
        if c.is_empty() {
            continue;
        }
        out.retain(|o| said(o).0 != said(&c).0);
        out.push(c);
    }
    out
}

/// A choice after the own mood `from` got the name `to`.
pub fn renamed_choice(choice: &str, from: &str, to: &str) -> String {
    let (mood, ..) = said(choice);
    if mood == from {
        format!("{}{to}", &choice[..choice.len() - mood.len()])
    } else {
        choice.to_string()
    }
}

/// Whether any of a song's choices is the user's (the others were only kept beside one).
pub fn has_choice(choices: &[String]) -> bool {
    choices.iter().any(|c| !said(c).2)
}

/// The user's own moods as player.json and library.json keep them, and read back (names that
/// cannot be one are left out).
pub fn own_moods_json(own: &[OwnMood]) -> Value {
    Value::Array(own.iter().map(|o| Obj::new().put("name", o.name.as_str()).put("auto", o.auto).build()).collect())
}

pub fn own_moods_from(v: Option<&Value>) -> Vec<OwnMood> {
    let mut out: Vec<OwnMood> = vec![];
    for o in v.and_then(Value::as_array).into_iter().flatten() {
        if let Ok(name) = own_mood_name(o.get("name").and_then(Value::as_str).unwrap_or(""), &out) {
            out.push(OwnMood { name, auto: o.get("auto").and_then(Value::as_bool).unwrap_or(false) });
        }
    }
    out
}

/// The choices of an edited song with every mood they do not name kept as `shown` has it
/// (2.43), so that neither the user's choices for other songs nor a new analysis change it:
/// the moods it is in first, as they are listed, then those of `MOODS` it is not in (an
/// edited song is in an own mood only when its choices say so).
pub fn keep_shown(choices: &[String], shown: Option<&Mood>) -> Vec<String> {
    let named = |m: &str| choices.iter().any(|c| said(c).0 == m);
    let is_in: Vec<&str> = shown.map(|s| s.moods().collect()).unwrap_or_default();
    let mut out = choices.to_vec();
    out.extend(is_in.iter().filter(|m| !named(m)).map(|m| format!("{KEEP}{m}")));
    out.extend(MOODS.iter().filter(|m| !named(m) && !is_in.contains(m)).map(|m| format!("{KEEP}{NOT}{m}")));
    out
}

/// Where a song stands for the learning: its tempo, loudness, key (major or minor) and
/// brightness, each scaled so that 1 is a clear difference (30 BPM, 6 dB, an octave of
/// brightness; major against minor counts 0.7, since the key is the least sure of
/// them).  None for a song without a mood (silent or too short).
pub fn features(m: &Mood) -> Option<[f64; 4]> {
    // (a song put into a mood before it was analysed has nothing measured)
    if m.mood.is_empty() || m.by == BY_YOU && m.bpm == 0 && m.brightness == 0.0 {
        return None;
    }
    let tempo = if m.bpm > 0 { ((m.bpm as f64 - 105.0) / 30.0).clamp(-3.0, 3.0) } else { 0.0 };
    let energy = ((m.energy - ENERGETIC_DB) / 6.0).clamp(-3.0, 3.0);
    let key = match m.mode.as_str() {
        "major" => 0.35,
        "minor" => -0.35,
        _ => 0.0,
    };
    let bright = if m.brightness > 0.0 { (m.brightness / BRIGHT_HZ).log2().clamp(-3.0, 3.0) } else { 0.0 };
    Some([tempo, energy, key, bright])
}

/// One of the user's choices the learning uses: where the song stands, the mood, and
/// whether it was put into it (true) or taken out of it.
struct Example {
    at: [f64; 4],
    mood: &'static str,
    added: bool,
}

/// Songs the user put into an own mood or took out of it, by how they sound.
#[derive(Default)]
struct OwnExamples<'a> {
    added: Vec<&'a [i8]>,
    removed: Vec<&'a [i8]>,
}

/// How alike two songs sound (`moodnet::sound()`): 1 for the same sound, about 0 for songs
/// with nothing in common, below 0 for opposite ones.
pub(crate) fn alike(a: &[i8], b: &[i8]) -> f64 {
    a.iter().zip(b).map(|(a, b)| *a as i32 * *b as i32).sum::<i32>() as f64 / (127.0 * 127.0)
}

/// Whether the app adds a song that sounds like `sound` to an own mood: it is as alike as
/// `OWN_MOOD_ALIKE` to the nearest `OWN_MOOD_SONGS` the user put into it on average, and
/// more like the nearest of them than like any song the user took out of it.
fn own_mood_fits(sound: &[i8], of: &OwnExamples) -> bool {
    if sound.is_empty() || of.added.len() < OWN_MOOD_SONGS {
        return false;
    }
    let mut near: Vec<f64> = of.added.iter().map(|x| alike(sound, x)).collect();
    near.sort_by(|a, b| b.total_cmp(a));
    let mean = near[..OWN_MOOD_SONGS].iter().sum::<f64>() / OWN_MOOD_SONGS as f64;
    mean >= OWN_MOOD_ALIKE && of.removed.iter().all(|x| alike(sound, x) < near[0])
}

fn mood_name(m: &str) -> &'static str {
    MOODS.iter().find(|x| **x == m).copied().unwrap_or("")
}

/// What the user's choices teach about a song at `at` whose analysis says `analysed`
/// (2.6.1, 1bd: every mood on its own): the nearest choices within `LEARN_RADIUS` vote
/// (closer ones more) for each mood they name, put into it or taken out of it.  The
/// analysis's mood stays unless the votes against it outweigh its own (`LEARN_PRIOR`),
/// and another mood is added when the votes for it outweigh that much: one choice closer
/// than a quarter of the radius does either, or two at half of it.  The moods in
/// `MOODS` order (none: songs like the ones taken out of a mood are left out of it too).
fn learned(at: &[f64; 4], analysed: &'static str, examples: &[Example]) -> Vec<&'static str> {
    let mut near: Vec<(f64, &Example)> = examples
        .iter()
        .map(|e| (at.iter().zip(e.at.iter()).map(|(a, b)| (a - b) * (a - b)).sum::<f64>().sqrt(), e))
        .filter(|(d, _)| *d < LEARN_RADIUS)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(LEARN_NEIGHBOURS);
    let mut votes: Vec<(&'static str, f64)> = MOODS.iter().map(|m| (*m, 0.0)).collect();
    for (d, e) in near {
        let w = 1.0 - d / LEARN_RADIUS;
        if let Some(v) = votes.iter_mut().find(|(m, _)| *m == e.mood) {
            v.1 += if e.added { w } else { -w };
        }
    }
    votes.into_iter().filter(|(m, v)| if *m == analysed { LEARN_PRIOR + v > 1e-9 } else { *v > LEARN_PRIOR + 1e-9 }).map(|(m, _)| m).collect()
}

/// The moods as the player shows them (2.6, 1am; 2.6.1, 1bd: a song can be in several):
/// the analysis's, with the user's choices (`PlayerState::song_moods`: a song put into a
/// mood is in it as well, a song taken out of a mood is not; the analysis decides the
/// moods the choices do not name), and for every analysed song what those choices teach
/// about the moods its own choices do not name (`learned()`), so songs like the ones the
/// user put into a mood go there too.  A song the user edited names every mood (2.43,
/// `keep_shown()`), so nothing but the user changes it.  The user's own moods (2.44, `own`)
/// have the songs the user put into them and, when they are automatic, the songs the user
/// never edited that sound like those (`own_mood_fits()`).  Songs the user put into a mood before they were
/// analysed are in it as well (with no other measurement).  The analysis's mood comes
/// first, `Mood::by` says which of the three decided.
pub fn with_choices(analysed: &HashMap<String, Mood>, choices: &std::collections::BTreeMap<String, Vec<String>>, own_moods: &[OwnMood]) -> HashMap<String, Mood> {
    if choices.is_empty() {
        return analysed.clone();
    }
    let mut own_examples: Vec<(&str, OwnExamples)> = own_moods.iter().filter(|o| o.auto).map(|o| (o.name.as_str(), OwnExamples::default())).collect();
    for (path, list) in choices {
        let Some(sound) = analysed.get(path).map(|m| m.sound.as_slice()).filter(|s| !s.is_empty()) else { continue };
        for (name, of) in own_examples.iter_mut() {
            match list.iter().map(|c| said(c)).find(|(m, _, kept)| m == name && !kept) {
                Some((_, true, _)) => of.added.push(sound),
                Some((_, false, _)) => of.removed.push(sound),
                None => {}
            }
        }
    }
    let mut examples: Vec<Example> = vec![];
    for (path, list) in choices {
        let Some(at) = analysed.get(path).and_then(features) else { continue };
        for c in list {
            let (mood, added, kept) = said(c);
            let mood = mood_name(mood);
            if !mood.is_empty() && !kept {
                examples.push(Example { at, mood, added });
            }
        }
    }
    let mut out = HashMap::with_capacity(analysed.len() + choices.len());
    for (path, m) in analysed {
        let own = mood_name(&m.mood);
        let alone: Vec<&'static str> = if own.is_empty() { vec![] } else { vec![own] };
        let taught: Vec<&str> = match features(m) {
            Some(at) if !examples.is_empty() => learned(&at, own, &examples),
            _ => alone.clone(),
        };
        let mine = choices.get(path).map(Vec::as_slice).unwrap_or(&[]);
        let names = MOODS.iter().copied().chain(own_moods.iter().map(|o| o.name.as_str()));
        let mut set: Vec<&str> = names
            .filter(|x| {
                // the song's own choice about a mood wins
                let chosen = mine.iter().map(|c| said(c)).find(|(mood, ..)| mood == x).map(|(_, is_in, _)| is_in);
                let added = || mine.is_empty() && own_examples.iter().any(|(name, of)| name == x && own_mood_fits(&m.sound, of));
                chosen.unwrap_or_else(|| taught.contains(x) || added())
            })
            .collect();
        // the moods an edited song kept come first, in their order, else the analysis's
        let kept = |x: &str| mine.iter().position(|c| said(c) == (x, true, true));
        set.sort_by_key(|x| kept(x).unwrap_or(mine.len() + usize::from(*x != own)));
        let mut shown = m.clone();
        shown.mood = set.first().map(|x| x.to_string()).unwrap_or_default();
        shown.also = set.iter().skip(1).map(|x| x.to_string()).collect();
        shown.by = if !mine.is_empty() {
            BY_YOU
        } else if set != alone {
            BY_LEARNING
        } else {
            BY_ANALYSIS
        };
        out.insert(path.clone(), shown);
    }
    for (path, list) in choices {
        let mut added: Vec<(bool, String)> = list.iter().map(|c| said(c)).filter(|(_, is_in, _)| *is_in).map(|(m, _, kept)| (!kept, m.to_string())).collect();
        added.sort_by_key(|(chosen, _)| *chosen);
        let added: Vec<String> = added.into_iter().map(|(_, m)| m).collect();
        if !out.contains_key(path) && !added.is_empty() {
            out.insert(path.clone(), Mood { mood: added[0].clone(), also: added[1..].to_vec(), by: BY_YOU, ..Default::default() });
        }
    }
    out
}

/// How many songs the user put into a mood or took out of one, among `tracks` (for the
/// Moods page's line on what the analysis learns from).
pub fn choices_count(tracks: &[Track], choices: &std::collections::BTreeMap<String, Vec<String>>) -> usize {
    if choices.is_empty() {
        return 0;
    }
    tracks.iter().filter(|t| choices.contains_key(&t.path)).count()
}

#[cfg(test)]
mod learning_tests {
    use super::*;
    use std::collections::BTreeMap;

    fn song(bpm: i64, energy: f64, mode: &str, brightness: f64) -> Mood {
        let tempo = tempo_label(bpm).to_string();
        let energy_label = energy_label(energy).to_string();
        let mood = mood_label(mode, 1.0, brightness, &tempo, &energy_label).to_string();
        Mood { bpm, energy, brightness, key: "A".into(), mode: mode.into(), key_strength: 1.0, tempo, energy_label, mood, seconds: 90.0, ..Default::default() }
    }

    fn one(path: &str, c: &str) -> (String, Vec<String>) {
        (path.to_string(), vec![c.to_string()])
    }

    #[test]
    fn choices_win_and_teach_similar_songs() {
        // a slow, quiet song in a minor key: Sad by the analysis
        let mut analysed = HashMap::new();
        analysed.insert("/m/a.flac".to_string(), song(80, -22.0, "minor", 1200.0));
        analysed.insert("/m/b.flac".to_string(), song(82, -21.5, "minor", 1250.0)); // just like it
        analysed.insert("/m/c.flac".to_string(), song(84, -22.5, "minor", 1150.0)); // just like it too
        analysed.insert("/m/far.flac".to_string(), song(150, -8.0, "minor", 3000.0)); // nothing like it: Intense
        assert!(analysed.values().filter(|m| m.bpm < 100).all(|m| m.mood == "Sad"));
        let moods = |m: &Mood| m.moods().map(str::to_string).collect::<Vec<_>>();
        // no choices: the analysis as it is
        let none = with_choices(&analysed, &BTreeMap::new(), &[]);
        assert_eq!(none, analysed);
        assert_eq!(clean_choice("Chill", &[]), "Chill");
        assert_eq!(clean_choice("not:Sad", &[]), "not:Sad");
        assert_eq!((clean_choice("Slow", &[]), clean_choice("not:", &[]), clean_choice("", &[])), (String::new(), String::new(), String::new()));
        // 2.6.1 (1bd): several per song, one per mood (the later wins), refused ones left out
        assert_eq!(clean_choices(["Chill", "not:Sad", "Slow", "Happy", "not:Chill", "Happy"], &[]), ["not:Sad", "not:Chill", "Happy"]);
        // the user adds a to Chill: a is in Sad (the analysis's) and Chill, and so are b and c,
        // so close to it
        let mut choices: BTreeMap<String, Vec<String>> = [one("/m/a.flac", "Chill")].into_iter().collect();
        let shown = with_choices(&analysed, &choices, &[]);
        assert_eq!((moods(&shown["/m/a.flac"]), shown["/m/a.flac"].by), (vec!["Sad".to_string(), "Chill".into()], BY_YOU));
        assert_eq!((moods(&shown["/m/b.flac"]), shown["/m/b.flac"].by), (vec!["Sad".to_string(), "Chill".into()], BY_LEARNING));
        assert_eq!((moods(&shown["/m/c.flac"]), shown["/m/c.flac"].by), (vec!["Sad".to_string(), "Chill".into()], BY_LEARNING));
        assert_eq!((moods(&shown["/m/far.flac"]), shown["/m/far.flac"].by), (vec!["Intense".to_string()], BY_ANALYSIS));
        assert!(shown["/m/b.flac"].in_mood("Chill") && shown["/m/b.flac"].in_mood("Sad") && !shown["/m/b.flac"].in_mood("Happy"));
        assert_eq!(shown["/m/b.flac"].bpm, 82, "only the moods change");
        assert_eq!(shown["/m/a.flac"].summary(), "Sad · Chill · Slow · 80 BPM");
        // the Moods page: a song counts on the card of each of its moods
        let tracks: Vec<Track> = analysed.keys().map(|p| Track { path: p.clone(), ..Default::default() }).collect();
        let counts = card_counts(&tracks, &shown);
        let n = |l: &str| counts.iter().find(|(x, _)| *x == l).unwrap().1;
        assert_eq!((n("Sad"), n("Chill"), n("Intense"), n("Happy")), (3, 3, 1, 0));
        assert_eq!(card_songs("mood", "Chill", &tracks, &shown).len(), 3);
        // c taken out of Chill: c is Sad only (its own choice wins), b weighs a's and c's
        choices.insert("/m/c.flac".to_string(), vec!["not:Chill".to_string()]);
        let shown = with_choices(&analysed, &choices, &[]);
        assert_eq!((moods(&shown["/m/c.flac"]), shown["/m/c.flac"].by), (vec!["Sad".to_string()], BY_YOU));
        assert_eq!(moods(&shown["/m/b.flac"]), ["Sad"], "a's vote for Chill and c's against it about cancel out");
        // taken out of Sad: a is in no mood, and so are the songs just like it
        let mut out: BTreeMap<String, Vec<String>> = [one("/m/a.flac", "not:Sad"), one("/m/c.flac", "not:Sad")].into_iter().collect();
        let shown = with_choices(&analysed, &out, &[]);
        assert_eq!((shown["/m/a.flac"].mood.as_str(), shown["/m/a.flac"].by), ("", BY_YOU));
        assert_eq!((shown["/m/b.flac"].mood.as_str(), shown["/m/b.flac"].by), ("", BY_LEARNING));
        assert_eq!(shown["/m/far.flac"].mood, "Intense");
        // put into two moods and taken out of the analysis's: Happy and Chill
        out.insert("/m/a.flac".to_string(), vec!["not:Sad".into(), "Happy".into(), "Chill".into()]);
        let shown = with_choices(&analysed, &out, &[]);
        assert_eq!(moods(&shown["/m/a.flac"]), ["Happy", "Chill"]);
        // a song put into moods before it was analysed is in them too
        out.insert("/m/new.flac".to_string(), vec!["Happy".into(), "not:Sad".into(), "Intense".into()]);
        let shown = with_choices(&analysed, &out, &[]);
        assert_eq!((moods(&shown["/m/new.flac"]), shown["/m/new.flac"].bpm), (vec!["Happy".to_string(), "Intense".into()], 0));
        assert_eq!(features(&shown["/m/new.flac"]), None, "it teaches nothing");
        assert_eq!(choices_count(&[], &out), 0);
    }

    /// 2.43: an edited song keeps all its moods, whatever the user chooses for songs like it
    /// and whatever a new analysis says; what it only kept teaches nothing.
    #[test]
    fn an_edited_song_stays_as_the_user_left_it() {
        let mut analysed: HashMap<String, Mood> = ["a", "b", "c", "d"].iter().map(|n| (n.to_string(), song(80, -22.0, "minor", 1200.0))).collect();
        let moods = |m: &Mood| m.moods().map(str::to_string).collect::<Vec<_>>();
        // b is in Sad (the analysis's) and Chill (learned from a); the user takes it out of
        // Chill and puts it into Happy: two moods, one of them the analysis's
        let mut choices: BTreeMap<String, Vec<String>> = [("a".to_string(), vec!["Chill".to_string()])].into_iter().collect();
        let shown = with_choices(&analysed, &choices, &[]);
        assert_eq!(moods(&shown["b"]), ["Sad", "Chill"]);
        let kept = keep_shown(&[], shown.get("b"));
        assert_eq!(kept, ["keep:Sad", "keep:Chill", "keep:not:Happy", "keep:not:Intense"]);
        let b = clean_choices(kept.iter().map(String::as_str).chain(["not:Chill", "Happy"]), &[]);
        assert_eq!(b, ["keep:Sad", "keep:not:Intense", "not:Chill", "Happy"]);
        assert_eq!(keep_shown(&b, shown.get("b")), b, "every mood is named: nothing to add");
        choices.insert("b".into(), b);
        assert_eq!(moods(&with_choices(&analysed, &choices, &[])["b"]), ["Sad", "Happy"]);
        // what b only kept (Sad, not Intense) teaches c nothing: a and b cancel out on Chill
        assert_eq!(moods(&with_choices(&analysed, &choices, &[])["c"]), ["Sad", "Happy"]);
        // songs just like it go out of Sad and into Intense: c follows, b does not
        for n in ["a", "d"] {
            choices.insert(n.into(), vec!["not:Sad".into(), "Intense".into()]);
        }
        let shown = with_choices(&analysed, &choices, &[]);
        assert_eq!((moods(&shown["b"]), shown["b"].by), (vec!["Sad".to_string(), "Happy".into()], BY_YOU));
        assert!(shown["c"].in_mood("Intense") && !shown["c"].in_mood("Sad"));
        // a new analysis hears b differently: the same moods in the same order
        analysed.get_mut("b").unwrap().mood = "Happy".into();
        assert_eq!(moods(&with_choices(&analysed, &choices, &[])["b"]), ["Sad", "Happy"]);
        // and so while it is not analysed at all
        analysed.remove("b");
        assert_eq!(moods(&with_choices(&analysed, &choices, &[])["b"]), ["Sad", "Happy"]);
        // unknown kept values are refused, as others are
        assert_eq!((clean_choice("keep:Slow", &[]), clean_choice("keep:", &[]), clean_choice("keep:not:Sad", &[]).as_str()), (String::new(), String::new(), "keep:not:Sad"));
    }

    /// 2.44: moods of the user's own: only the user's songs, or also songs that sound like them.
    #[test]
    fn own_moods_have_the_users_songs_and_the_ones_like_them() {
        // sounds on a quarter circle, 0 to 90 degrees apart
        let sounding = |degrees: f64| {
            let (y, x) = degrees.to_radians().sin_cos();
            Mood { sound: vec![(127.0 * x).round() as i8, (127.0 * y).round() as i8], ..song(80, -22.0, "minor", 1200.0) }
        };
        let analysed: HashMap<String, Mood> = [("a", 0.0), ("b", 10.0), ("c", 20.0), ("near", 30.0), ("edited", 15.0), ("far", 85.0)].into_iter().map(|(n, d)| (n.to_string(), sounding(d))).collect();
        let own = |auto| [OwnMood { name: "Night Drive".into(), auto }];
        let put = |names: &[&str]| -> BTreeMap<String, Vec<String>> { names.iter().map(|n| (n.to_string(), keep_shown(&["Night Drive".into()], analysed.get(*n)))).collect() };
        let is_in = |choices: &BTreeMap<String, Vec<String>>, auto: bool| {
            let shown = with_choices(&analysed, choices, &own(auto));
            let mut v: Vec<String> = shown.iter().filter(|(_, m)| m.in_mood("Night Drive")).map(|(n, _)| n.clone()).collect();
            v.sort();
            v
        };
        // two songs are too few to go by; from three on the app adds what sounds like them
        assert_eq!(is_in(&put(&["a", "b"]), true), ["a", "b"]);
        let mut choices = put(&["a", "b", "c"]);
        assert_eq!(is_in(&choices, true), ["a", "b", "c", "edited", "near"]);
        assert_eq!(is_in(&choices, false), ["a", "b", "c"], "only the user's songs");
        let shown = with_choices(&analysed, &choices, &own(true));
        assert_eq!((shown["near"].moods().collect::<Vec<_>>(), shown["near"].by), (vec!["Sad", "Night Drive"], BY_LEARNING));
        assert_eq!((shown["a"].moods().collect::<Vec<_>>(), shown["a"].by), (vec!["Sad", "Night Drive"], BY_YOU));
        // a song whose moods the user edited is not added by itself
        choices.insert("edited".into(), keep_shown(&["Chill".into()], None));
        assert_eq!(is_in(&choices, true), ["a", "b", "c", "near"]);
        // one taken out of it, and what sounds more like that one than like the others, stay out
        choices.insert("near".into(), keep_shown(&["not:Night Drive".into()], shown.get("near")));
        assert_eq!(is_in(&choices, true), ["a", "b", "c"]);
        // choices naming a mood that is gone are refused, and a name must be free and usable
        assert_eq!((clean_choice("keep:Night Drive", &own(true)).as_str(), clean_choice("Night Drive", &[]).as_str()), ("keep:Night Drive", ""));
        assert_eq!(own_mood_name("  Late   Night ", &own(true)).as_deref(), Ok("Late Night"));
        for bad in ["", "night drive", "SAD", "a; b", "Not: happy", &"x".repeat(41)] {
            assert!(own_mood_name(bad, &own(true)).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_far_choice_teaches_nothing() {
        let mut analysed = HashMap::new();
        analysed.insert("/m/a.flac".to_string(), song(80, -22.0, "minor", 1200.0));
        analysed.insert("/m/b.flac".to_string(), song(140, -9.0, "major", 2500.0));
        let choices: BTreeMap<String, Vec<String>> = [one("/m/b.flac", "Sad")].into_iter().collect();
        let shown = with_choices(&analysed, &choices, &[]);
        assert_eq!((shown["/m/a.flac"].mood.as_str(), shown["/m/a.flac"].by), ("Sad", BY_ANALYSIS));
        let b = &shown["/m/b.flac"];
        assert!(b.in_mood("Sad") && b.in_mood(&analysed["/m/b.flac"].mood) && b.mood == analysed["/m/b.flac"].mood, "{b:?}");
        // features: 1 is a clear difference
        let f = features(&analysed["/m/a.flac"]).unwrap();
        assert!((f[0] - (80.0 - 105.0) / 30.0).abs() < 1e-12 && (f[1] + 1.0).abs() < 1e-12 && f[2] < 0.0);
        assert_eq!(features(&Mood::default()), None, "no mood, no place");
    }
}
