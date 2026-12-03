//! A small synthetic music library for the detection tests: real and fake
//! hi-res files made with FFmpeg from noise shaped like music.  Nothing is
//! committed; every file is made when a test first asks for the library.
//!
//! This is the Rust version of what `tests/conftest.py` built for the Python
//! tests until development moved to Rust only (2026-12-03).  The samples are
//! not the same as NumPy's (another random generator), only their character.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use realfft::num_complex::Complex;
use realfft::RealFftPlanner;

/// SplitMix64 with Box-Muller normals: deterministic per seed.
pub struct Rng {
    state: u64,
    spare: Option<f64>,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng { state: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03, spare: None }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    pub fn random(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn normal(&mut self) -> f64 {
        if let Some(s) = self.spare.take() {
            return s;
        }
        let u1 = 1.0 - self.random();
        let u2 = self.random();
        let r = (-2.0 * u1.ln()).sqrt();
        let t = 2.0 * std::f64::consts::PI * u2;
        self.spare = Some(r * t.sin());
        r * t.cos()
    }

    pub fn laplace(&mut self, scale: f64) -> f64 {
        let u = self.random() - 0.5;
        -scale * u.signum() * (1.0 - 2.0 * u.abs()).max(f64::MIN_POSITIVE).ln()
    }
}

/// Interleaved stereo samples (frames × 2).
pub type Stereo = Vec<[f64; 2]>;

fn irfft(spec: &mut [Complex<f64>], n: usize) -> Vec<f64> {
    let c2r = RealFftPlanner::<f64>::new().plan_fft_inverse(n);
    spec[0].im = 0.0;
    if n % 2 == 0 {
        let last = spec.len() - 1;
        spec[last].im = 0.0;
    }
    let mut out = vec![0.0; n];
    c2r.process(spec, &mut out).expect("inverse FFT");
    out.iter().map(|v| v / n as f64).collect()
}

fn rfft(x: &[f64]) -> Vec<Complex<f64>> {
    let n = x.len();
    let r2c = RealFftPlanner::<f64>::new().plan_fft_forward(n);
    let mut input = x.to_vec();
    let mut spec = r2c.make_output_vec();
    r2c.process(&mut input, &mut spec).expect("forward FFT");
    spec
}

/// Stereo pink-ish noise with a smooth roll-off, standing in for music: the
/// spectrum falls about 3 dB/octave and, with `top_hz`, fades out gently above
/// it (`order` × 6 dB/octave).  Peak −12 dBFS.
pub fn music_like(fs: u32, seconds: f64, top_hz: Option<f64>, seed: u64, order: i32) -> Stereo {
    let mut rng = Rng::new(seed);
    let n = (fs as f64 * seconds) as usize;
    let bins = n / 2 + 1;
    let mut chans = Vec::new();
    for _ in 0..2 {
        let mut spec: Vec<Complex<f64>> = (0..bins)
            .map(|k| {
                let f = k as f64 * fs as f64 / n as f64;
                let mut shape = 1.0 / f.max(20.0).sqrt();
                if let Some(top) = top_hz {
                    shape /= 1.0 + (f / top).powi(order);
                }
                Complex::new(rng.normal() * shape, rng.normal() * shape)
            })
            .collect();
        chans.push(irfft(&mut spec, n));
    }
    let peak = chans.iter().flatten().fold(0.0f64, |m, v| m.max(v.abs()));
    let g = 10f64.powf(-12.0 / 20.0) / peak;
    (0..n).map(|i| [chans[0][i] * g, chans[1][i] * g]).collect()
}

/// What an analogue-to-digital converter running at `fs` adds: white thermal
/// noise (`noise_dbfs` over a 20 kHz band) and a half-band style anti-alias
/// filter, flat to 0.4535·fs and −6 dB at Nyquist.
pub fn converter(x: &Stereo, fs: u32, noise_dbfs: f64, seed: u64) -> Stereo {
    let mut rng = Rng::new(seed);
    let n = x.len();
    let sigma = 0.707 * 10f64.powf(noise_dbfs / 20.0) * (fs as f64 / 2.0 / 20000.0).sqrt();
    let noisy: Vec<[f64; 2]> = x.iter().map(|s| [s[0] + rng.normal() * sigma, s[1] + rng.normal() * sigma]).collect();
    let mut out = vec![[0.0; 2]; n];
    for c in 0..2 {
        let ch: Vec<f64> = noisy.iter().map(|s| s[c]).collect();
        let mut spec = rfft(&ch);
        for (k, v) in spec.iter_mut().enumerate() {
            let f = k as f64 / n as f64;
            let g = ((f - 0.4535) / (0.5465 - 0.4535)).clamp(0.0, 1.0);
            *v *= 0.5 + 0.5 * (std::f64::consts::PI * g).cos();
        }
        for (i, v) in irfft(&mut spec, n).into_iter().enumerate() {
            out[i][c] = v;
        }
    }
    out
}

pub fn ffmpeg() -> String {
    realhires::probe::tool("ffmpeg").to_string_lossy().into_owned()
}

/// Pipe float64 stereo samples into FFmpeg and encode with `out_args`.
pub fn ffmpeg_write(path: &Path, x: &Stereo, fs: u32, out_args: &[&str]) -> String {
    let mut child = Command::new(ffmpeg())
        .args(["-v", "error", "-y", "-f", "f64le", "-ar", &fs.to_string(), "-ac", "2", "-i", "-"])
        .args(out_args)
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("start ffmpeg");
    let mut bytes = Vec::with_capacity(x.len() * 16);
    for s in x {
        bytes.extend_from_slice(&s[0].to_le_bytes());
        bytes.extend_from_slice(&s[1].to_le_bytes());
    }
    child.stdin.take().unwrap().write_all(&bytes).expect("write samples to ffmpeg");
    assert!(child.wait().unwrap().success(), "ffmpeg failed to write {}", path.display());
    path.to_string_lossy().into_owned()
}

pub fn ffmpeg_convert(src: &str, dst: &Path, out_args: &[&str]) -> String {
    let ok = Command::new(ffmpeg())
        .args(["-v", "error", "-y", "-i", src])
        .args(out_args)
        .arg(dst)
        .status()
        .expect("start ffmpeg")
        .success();
    assert!(ok, "ffmpeg failed to make {}", dst.display());
    dst.to_string_lossy().into_owned()
}

fn ffmpeg_text(arg: &str) -> String {
    Command::new(ffmpeg())
        .args(["-hide_banner", arg])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Name of an available MP3 encoder, or None (some FFmpeg builds have none).
pub fn mp3_encoder() -> Option<&'static str> {
    let encoders = ffmpeg_text("-encoders");
    ["libmp3lame", "libshine"].into_iter().find(|name| encoders.contains(&format!(" {name} ")))
}

/// High-quality resampling: soxr when FFmpeg has it, else a long swr filter.
pub fn hq_resample(rate: u32) -> Vec<String> {
    let filter = if ffmpeg_text("-buildconf").contains("--enable-libsoxr") {
        format!("aresample={rate}:resampler=soxr")
    } else {
        format!("aresample={rate}:filter_size=128:cutoff=0.95:phase_shift=10")
    };
    vec!["-af".into(), filter]
}

fn conv(src: &str, dst: &Path, pre: &[String], post: &[&str]) -> String {
    let mut args: Vec<&str> = pre.iter().map(|s| s.as_str()).collect();
    args.extend_from_slice(post);
    ffmpeg_convert(src, dst, &args)
}

/// The library's folder and its files by name, made once per test binary.
pub fn library() -> &'static (PathBuf, BTreeMap<&'static str, String>) {
    static LIB: OnceLock<(PathBuf, BTreeMap<&'static str, String>)> = OnceLock::new();
    LIB.get_or_init(build_library)
}

fn build_library() -> (PathBuf, BTreeMap<&'static str, String>) {
    let d = std::env::temp_dir().join(format!("realhires-detection-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let mut files = BTreeMap::new();
    let flac24 = ["-c:a", "flac", "-sample_fmt", "s32"];
    let pcm24 = ["-c:a", "pcm_s24le"];

    // Genuine 24/96 with ultrasonic content up to ~40 kHz, 24/192 and 24/48.
    files.insert("real_24_96", ffmpeg_write(&d.join("real_24_96.flac"), &music_like(96000, 6.0, Some(40000.0), 0, 2), 96000, &flac24));
    files.insert("real_24_192", ffmpeg_write(&d.join("real_24_192.wav"), &music_like(192000, 4.0, Some(70000.0), 0, 2), 192000, &pcm24));
    files.insert("real_24_48", ffmpeg_write(&d.join("real_24_48.wav"), &music_like(48000, 6.0, None, 0, 2), 48000, &pcm24));

    // CD master (16/44.1).
    let cd = ffmpeg_write(&d.join("cd_16_44.wav"), &music_like(44100, 6.0, None, 0, 2), 44100, &["-c:a", "pcm_s16le"]);
    files.insert("cd_16_44", cd.clone());

    // Fakes: the CD master upsampled to 24/96 (soxr) and 24/192 (FFmpeg's default resampler).
    files.insert("fake_up_44_to_96", conv(&cd, &d.join("fake_up_44_to_96.flac"), &hq_resample(96000), &flac24));
    files.insert("fake_up_44_to_192", ffmpeg_convert(&cd, &d.join("fake_up_44_to_192.wav"), &["-ar", "192000", "-c:a", "pcm_s24le"]));
    // A 48 kHz master upsampled to 96 kHz, with soxr and with the default (soft) resampler.
    let m48 = ffmpeg_write(&d.join("m48.wav"), &music_like(48000, 6.0, None, 3, 2), 48000, &["-c:a", "pcm_s16le"]);
    files.insert("fake_up_48_to_96", conv(&m48, &d.join("fake_up_48_to_96.wav"), &hq_resample(96000), &pcm24));
    files.insert("fake_up_48_to_96_swr", ffmpeg_convert(&m48, &d.join("fake_up_48_to_96_swr.wav"), &["-ar", "96000", "-c:a", "pcm_s24le"]));

    // No change of rate: a CD master made 24-bit with a volume change, with dither only,
    // or made float with a gain.
    files.insert("fake_gain_16_to_24", ffmpeg_convert(&cd, &d.join("fake_gain_16_to_24.flac"), &["-af", "volume=-3dB", "-c:a", "flac", "-sample_fmt", "s32"]));
    let mut rng = Rng::new(2);
    let dithered: Stereo = music_like(44100, 6.0, None, 6, 2)
        .into_iter()
        .map(|s| {
            let mut out = [0.0; 2];
            for c in 0..2 {
                let x16 = (s[c] * 32768.0).round_ties_even() / 32768.0;
                let (a, b) = (rng.random(), rng.random());
                out[c] = (x16 * 8388608.0 + a - b).round_ties_even() / 8388608.0;
            }
            out
        })
        .collect();
    files.insert("fake_dither_16_to_24", ffmpeg_write(&d.join("fake_dither_16_to_24.wav"), &dithered, 44100, &pcm24));
    files.insert("fake_gain_16_to_float", ffmpeg_convert(&cd, &d.join("fake_gain_16_to_float.wav"), &["-af", "volume=-1.5dB", "-c:a", "pcm_f32le"]));

    // Genuine 96 kHz transfer of a dull analogue recording: nothing above ~10 kHz
    // but the converter's own noise floor, which reaches 43 kHz.
    let analog = converter(&music_like(96000, 6.0, Some(4000.0), 8, 8), 96000, -115.0, 9);
    files.insert("analog_transfer_96", ffmpeg_write(&d.join("analog_transfer_96.wav"), &analog, 96000, &pcm24));
    // Fake: a dull 48 kHz analogue transfer (converter noise included) upsampled to 96 kHz.
    let dull48 = ffmpeg_write(&d.join("dull48.wav"), &converter(&music_like(48000, 6.0, Some(6000.0), 8, 6), 48000, -115.0, 9), 48000, &pcm24);
    files.insert("fake_dull_up_48_to_96", conv(&dull48, &d.join("fake_dull_up_48_to_96.wav"), &hq_resample(96000), &pcm24));
    // Fake: a 96 kHz master upsampled to 192 kHz.
    let m96 = ffmpeg_write(&d.join("m96.wav"), &music_like(96000, 4.0, None, 4, 2), 96000, &pcm24);
    files.insert("fake_up_96_to_192", conv(&m96, &d.join("fake_up_96_to_192.wav"), &hq_resample(192000), &pcm24));

    // Fakes: 16-bit audio zero-padded into a 24/96 container and into 32-bit float.
    let s16 = ffmpeg_write(&d.join("s16_96.wav"), &music_like(96000, 6.0, Some(40000.0), 5, 2), 96000, &["-c:a", "pcm_s16le"]);
    files.insert("fake_padded_16_in_24", ffmpeg_convert(&s16, &d.join("fake_padded_16_in_24.flac"), &flac24));
    files.insert("fake_padded_16_in_float", ffmpeg_convert(&s16, &d.join("fake_padded_16_in_float.wav"), &["-c:a", "pcm_f32le"]));

    // MP3-sourced files (left out when this FFmpeg has no MP3 encoder).
    if let Some(enc) = mp3_encoder() {
        let mp3 = ffmpeg_convert(&cd, &d.join("src.mp3"), &["-c:a", enc, "-b:a", "128k"]);
        files.insert("fake_from_mp3", conv(&mp3, &d.join("fake_from_mp3.flac"), &hq_resample(96000), &flac24));
        files.insert("fake_flac_cd", ffmpeg_convert(&mp3, &d.join("fake_flac_cd.flac"), &["-c:a", "flac", "-sample_fmt", "s16"]));
        files.insert("lossy_mp3", mp3);
    }

    // Ambiguous: a 96 kHz file whose content fades out well below 22 kHz.  And silence.
    files.insert("dull_96", ffmpeg_write(&d.join("dull_96.wav"), &music_like(96000, 6.0, Some(4000.0), 7, 8), 96000, &pcm24));
    files.insert("silence", ffmpeg_write(&d.join("silence.wav"), &vec![[0.0; 2]; 96000], 96000, &pcm24));

    // Only the files the tests use stay in the folder (the CLI test scans all of it).
    for helper in ["m48.wav", "dull48.wav", "m96.wav", "s16_96.wav"] {
        let _ = std::fs::remove_file(d.join(helper));
    }
    (d, files)
}
