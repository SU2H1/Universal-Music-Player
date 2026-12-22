//! The listening part of the mood analysis (moods.rs): YAMNet, Google's small sound
//! classifier (3.2 million weights, trained on AudioSet, Apache-2.0), run on this computer.
//! What it is used for here is not its 521 sound classes but the 1,024 numbers before them,
//! which describe how a second of sound sounds.  The weights are `assets/moodnet/yamnet.bin`,
//! made by `rust/tools/gen_moodnet.py` (batch normalisation folded in, one byte per weight).

use std::sync::OnceLock;

use realfft::RealFftPlanner;

/// The network hears mono sound at this rate.
pub const RATE: u32 = 16000;
/// Samples and hop of one spectrum, and its FFT.
const WINDOW: usize = 400;
const HOP: usize = 160;
const FFT: usize = 512;
const MEL_MIN_HZ: f64 = 125.0;
const MEL_MAX_HZ: f64 = 7500.0;
const LOG_OFFSET: f64 = 0.001;
/// One patch: 96 spectra (0.96 s) of 64 mel bands.
const FRAMES: usize = 96;
const BANDS: usize = 64;
/// Samples one patch needs.
pub const PATCH: usize = WINDOW + (FRAMES - 1) * HOP;
/// Numbers that describe a patch.
pub const SIZE: usize = 1024;

const DATA: &[u8] = include_bytes!("../../../../assets/moodnet/yamnet.bin");
/// The linear model of `feeling()`: for pleasant, then lively, an offset and a weight per
/// number (little-endian f32), made by `rust/tools/train_moods.py`.
const HEAD: &[u8] = include_bytes!("../../../../assets/moodnet/feeling.bin");
/// The linear model of `sound()`: for each of its numbers an offset and a weight per number
/// heard, made by the same script.
const DIRECTIONS: &[u8] = include_bytes!("../../../../assets/moodnet/sound.bin");
/// Numbers of `sound()`.
pub const SOUND: usize = 32;
/// Numbers of `measured()`.
pub const MEASURED: usize = 4;
const MAGIC: &[u8] = b"UMPMOOD1";
/// (stride, output channels) of the 13 pairs of a depthwise and a pointwise convolution
/// after the first one, which has 32 channels.
const FIRST: usize = 32;
const PAIRS: [(usize, usize); 13] = [
    (1, 64),
    (2, 128),
    (1, 128),
    (2, 256),
    (1, 256),
    (2, 512),
    (1, 512),
    (1, 512),
    (1, 512),
    (1, 512),
    (1, 512),
    (2, 1024),
    (1, 1024),
];

struct Layer {
    weights: Vec<f32>,
    bias: Vec<f32>,
}

struct Net {
    /// 3 × 3 × 32
    first: Layer,
    /// (3 × 3 × in, in × out)
    pairs: Vec<(Layer, Layer)>,
    /// per band: the first FFT bin and the weights from there
    mel: Vec<(usize, Vec<f64>)>,
    hann: Vec<f64>,
}

fn layer(data: &mut &[u8], inputs: usize, outputs: usize) -> Layer {
    let mut take = |n: usize| {
        let (a, b) = data.split_at(n);
        *data = b;
        a
    };
    let floats = |b: &[u8]| b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect::<Vec<f32>>();
    let n = take(4);
    assert_eq!(u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize, outputs, "yamnet.bin");
    let scale = floats(take(4 * outputs));
    let bias = floats(take(4 * outputs));
    let weights = take(inputs * outputs).iter().enumerate().map(|(i, b)| *b as i8 as f32 * scale[i % outputs]).collect();
    Layer { weights, bias }
}

fn mel(hz: f64) -> f64 {
    1127.0 * (hz / 700.0).ln_1p()
}

fn mel_bands() -> Vec<(usize, Vec<f64>)> {
    let (lo, hi) = (mel(MEL_MIN_HZ), mel(MEL_MAX_HZ));
    let edge = |i: usize| lo + (hi - lo) * i as f64 / (BANDS + 1) as f64;
    (0..BANDS)
        .map(|b| {
            let (a, c, z) = (edge(b), edge(b + 1), edge(b + 2));
            let all: Vec<(usize, f64)> = (1..=FFT / 2)
                .map(|k| {
                    let m = mel(k as f64 * RATE as f64 / FFT as f64);
                    (k, ((m - a) / (c - a)).min((z - m) / (z - c)))
                })
                .filter(|(_, w)| *w > 0.0)
                .collect();
            (all.first().map_or(0, |x| x.0), all.into_iter().map(|x| x.1).collect())
        })
        .collect()
}

fn net() -> &'static Net {
    static NET: OnceLock<Net> = OnceLock::new();
    NET.get_or_init(|| {
        let mut data = DATA.strip_prefix(MAGIC).expect("yamnet.bin");
        let first = layer(&mut data, 9, FIRST);
        let mut inputs = FIRST;
        let pairs = PAIRS
            .iter()
            .map(|&(_, outputs)| {
                let pair = (layer(&mut data, 9, inputs), layer(&mut data, inputs, outputs));
                inputs = outputs;
                pair
            })
            .collect();
        let hann = (0..WINDOW).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / WINDOW as f64).cos()).collect();
        Net { first, pairs, mel: mel_bands(), hann }
    })
}

/// The log mel spectrogram of one patch (`PATCH` samples), FRAMES × BANDS.
fn log_mel(net: &Net, x: &[f32], fft: &dyn realfft::RealToComplex<f64>) -> Vec<f32> {
    let mut input = fft.make_input_vec();
    let mut output = fft.make_output_vec();
    let mut out = Vec::with_capacity(FRAMES * BANDS);
    for i in 0..FRAMES {
        input.fill(0.0);
        for ((d, s), w) in input.iter_mut().zip(&x[i * HOP..i * HOP + WINDOW]).zip(&net.hann) {
            *d = *s as f64 * w;
        }
        let _ = fft.process(&mut input, &mut output);
        for (start, weights) in &net.mel {
            let sum: f64 = weights.iter().zip(&output[*start..]).map(|(w, z)| w * z.norm()).sum();
            out.push((sum + LOG_OFFSET).ln() as f32);
        }
    }
    out
}

/// The rows (or columns) of the input a 3-wide kernel at output position `i` covers:
/// (kernel index, input position), TensorFlow's "same" padding.
fn covered(i: usize, stride: usize, size: usize) -> impl Iterator<Item = (usize, usize)> {
    let before = if stride == 1 { 1 } else { 0 };
    (0..3).filter_map(move |k| (i * stride + k).checked_sub(before).filter(|p| *p < size).map(|p| (k, p)))
}

fn relu(x: &mut [f32], bias: &[f32]) {
    for row in x.chunks_exact_mut(bias.len()) {
        for (v, b) in row.iter_mut().zip(bias) {
            *v = (*v + b).max(0.0);
        }
    }
}

/// What the network makes of one patch's spectrogram: SIZE numbers.
fn forward(net: &Net, patch: &[f32]) -> Vec<f32> {
    let (mut h, mut w) = (FRAMES / 2, BANDS / 2);
    let mut x = vec![0.0f32; h * w * FIRST];
    for (at, row) in x.chunks_exact_mut(FIRST).enumerate() {
        for (ki, r) in covered(at / w, 2, FRAMES) {
            for (kj, c) in covered(at % w, 2, BANDS) {
                let v = patch[r * BANDS + c];
                let k = &net.first.weights[(ki * 3 + kj) * FIRST..][..FIRST];
                for (o, k) in row.iter_mut().zip(k) {
                    *o += v * k;
                }
            }
        }
    }
    relu(&mut x, &net.first.bias);
    let mut inputs = FIRST;
    for ((depth, point), &(stride, outputs)) in net.pairs.iter().zip(&PAIRS) {
        let (nh, nw) = (h / stride, w / stride);
        let mut d = vec![0.0f32; nh * nw * inputs];
        for (at, row) in d.chunks_exact_mut(inputs).enumerate() {
            for (ki, r) in covered(at / nw, stride, h) {
                for (kj, c) in covered(at % nw, stride, w) {
                    let v = &x[(r * w + c) * inputs..][..inputs];
                    let k = &depth.weights[(ki * 3 + kj) * inputs..][..inputs];
                    for ((o, v), k) in row.iter_mut().zip(v).zip(k) {
                        *o += v * k;
                    }
                }
            }
        }
        relu(&mut d, &depth.bias);
        let mut p = vec![0.0f32; nh * nw * outputs];
        // p = d × point: (places × inputs) by (inputs × outputs)
        unsafe {
            matrixmultiply::sgemm(
                nh * nw,
                inputs,
                outputs,
                1.0,
                d.as_ptr(),
                inputs as isize,
                1,
                point.weights.as_ptr(),
                outputs as isize,
                1,
                0.0,
                p.as_mut_ptr(),
                outputs as isize,
                1,
            );
        }
        relu(&mut p, &point.bias);
        (x, h, w, inputs) = (p, nh, nw, outputs);
    }
    let mut mean = vec![0.0f32; SIZE];
    for row in x.chunks_exact(SIZE) {
        for (m, v) in mean.iter_mut().zip(row) {
            *m += v;
        }
    }
    let n = (h * w) as f32;
    mean.iter_mut().for_each(|m| *m /= n);
    mean
}

/// Where the patches start: at most `most` of them, spread evenly over `len` samples,
/// none overlapping.  A sound shorter than one patch has none.
fn starts(len: usize, most: usize) -> Vec<usize> {
    let n = (len / PATCH).min(most);
    match n {
        0 => vec![],
        1 => vec![(len - PATCH) / 2],
        n => (0..n).map(|i| ((len - PATCH) as u128 * i as u128 / (n - 1) as u128) as usize).collect(),
    }
}

/// What `feeling()` goes by: the average of what the network heard in a song, then
/// `measured()`.  Empty when the network heard nothing (a song shorter than a second).
pub fn describe(heard: &[Vec<f32>], m: &crate::moods::Mood) -> Vec<f64> {
    if heard.is_empty() {
        return vec![];
    }
    let n = heard.len() as f64;
    (0..SIZE).map(|i| heard.iter().map(|p| p[i] as f64).sum::<f64>() / n).chain(measured(m)).collect()
}

/// How pleasant and how lively a song sounds (above 0; below: dark, calm), about -1 to 1
/// each, from its `describe()`: a linear model of what people wrote about songs
/// (`assets/moodnet/README.md`).
pub fn feeling(x: &[f64]) -> Option<(f64, f64)> {
    if x.len() != SIZE + MEASURED {
        return None;
    }
    let of = linear(HEAD, 1 + SIZE + MEASURED, x);
    Some((of[0], of[1]))
}

/// How a song sounds in a few numbers, from its `describe()`: two songs sound alike when
/// theirs point the same way (their products add up to nearly 127²).  Empty for a song the
/// network did not hear.
pub fn sound(x: &[f64]) -> Vec<i8> {
    if x.len() != SIZE + MEASURED {
        return vec![];
    }
    let of = linear(DIRECTIONS, 1 + SIZE, &x[..SIZE]);
    let length = of.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-9);
    of.iter().map(|v| (v / length * 127.0).round() as i8).collect()
}

/// Each row (an offset, then a weight per number) of `rows` applied to `x`.
fn linear(rows: &[u8], width: usize, x: &[f64]) -> Vec<f64> {
    let rows: Vec<f64> = rows.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f64).collect();
    rows.chunks_exact(width).map(|w| w[0] + w[1..].iter().zip(x).map(|(w, x)| w * x).sum::<f64>()).collect()
}

/// A song's loudness, brightness, tempo and key as the linear model takes them.
fn measured(m: &crate::moods::Mood) -> [f64; MEASURED] {
    let major = if m.mode == "major" { 1.0 } else { -1.0 };
    [
        m.energy / 6.0,
        (m.brightness.max(1.0) / crate::moods::BRIGHT_HZ).log2(),
        if m.bpm > 0 { (m.bpm as f64 - 105.0) / 30.0 } else { 0.0 },
        major * m.key_strength.min(0.3) / 0.1,
    ]
}

/// What the network hears in mono samples at `RATE` Hz: SIZE numbers for each of at most
/// `most` patches of about a second, spread over the whole sound; silent ones are left out.
pub fn listen(x: &[f32], most: usize) -> Vec<Vec<f32>> {
    let net = net();
    let fft = RealFftPlanner::<f64>::new().plan_fft_forward(FFT);
    let patches = starts(x.len(), most).into_iter().map(|s| &x[s..s + PATCH]).filter(|p| !silent(p));
    patches.map(|p| forward(net, &log_mel(net, p, fft.as_ref()))).collect()
}

/// A pause, or the silence before a hidden track, says nothing about the song.
fn silent(x: &[f32]) -> bool {
    let power = x.iter().map(|v| *v as f64 * *v as f64).sum::<f64>() / x.len() as f64;
    10.0 * power.max(1e-20).log10() < crate::moods::SILENCE_DB
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_are_spread_over_the_whole_song() {
        assert!(starts(PATCH - 1, 5).is_empty());
        assert_eq!(starts(PATCH, 5), [0]);
        assert_eq!(starts(PATCH * 2, 5), [0, PATCH]);
        let s = starts(PATCH * 100, 5);
        assert_eq!((s.len(), s[0], s[4]), (5, 0, PATCH * 99));
        // a second of sound and a second of silence: one patch is heard
        let mut x = vec![0.1f32; PATCH];
        x.extend(vec![0.0; PATCH]);
        assert_eq!(listen(&x, 60).len(), 1);
    }

    /// The network against a NumPy version of YAMNet with Google's own weights (before they
    /// were made one byte each), on one second of tones and clicks.
    #[test]
    fn hears_what_google_s_network_hears() {
        let mut noise: i64 = 777;
        let tau = 2.0 * std::f64::consts::PI;
        let x: Vec<f32> = (0..PATCH)
            .map(|i| {
                let t = i as f64 / RATE as f64;
                noise = (1103515245 * noise + 12345).rem_euclid(1 << 31);
                let click = ((noise >> 15) as f64 / 32768.0 - 1.0) * 0.1 * (-30.0 * (t % 0.5)).exp();
                (0.2 * (tau * 220.0 * t).sin() + 0.15 * (tau * 277.18 * t).sin() + 0.1 * (tau * 1318.5 * t).sin() * (-6.0 * (t % 0.25)).exp() + click) as f32
            })
            .collect();
        let want = crate::json::parse(include_str!("../tests/moodnet_reference.json")).unwrap();
        let want: Vec<f64> = want.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
        let got: Vec<f64> = listen(&x, 1)[0].iter().map(|v| *v as f64).collect();
        let r = crate::moods::correlation(&got, &want);
        assert!(got.len() == SIZE && r > 0.99, "{r}");
        let far = got.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(far < 0.3, "{far}");
    }
}
