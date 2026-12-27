//! Recognising AAC inside a lossless file.
//!
//! AAC cuts a song into frames of 1,024 samples, turns each into 1,024 frequency values
//! (an MDCT of 2,048 windowed samples) and stores every value rounded to one of the
//! steps `q^(4/3) * 2^(e/4)`.  The decoder's output keeps that: whoever lays the same MDCT on
//! the same frame grid gets the rounded values back, only blurred by the 16-bit rounding of
//! the lossless file.  Real recordings show no such steps on any grid.
//!
//! The Quality Check looks for it in every lossless file (2.61.0): the spectral test alone
//! misses AAC whose low-pass is soft (the user's album: 5 of 13 songs passed as genuine).
//! `aacback` reads the values back out and `aacfile` makes an AAC file of them again.

use std::sync::{Arc, OnceLock};

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

/// Samples per AAC frame.
pub const FRAME: usize = 1024;
/// Samples an MDCT of a frame looks at.
pub const WINDOW: usize = 2 * FRAME;
const SHORT: usize = 128;
/// Values a short window sits in from the frame's start.
const SHORT_FROM: usize = 448;

/// Scale factor bands of 44.1 and 48 kHz (ISO/IEC 14496-3, tables 4.129 and 4.130).
pub const BANDS: [usize; 50] = [
    0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 48, 56, 64, 72, 80, 88, 96, 108, 120, 132, 144, 160, 176, 196, 216, 240,
    264, 292, 320, 352, 384, 416, 448, 480, 512, 544, 576, 608, 640, 672, 704, 736, 768, 800, 832, 864, 896, 928, 1024,
];
pub const SHORT_BANDS: [usize; 15] = [0, 4, 8, 12, 16, 20, 28, 36, 44, 56, 68, 80, 96, 112, 128];

/// How a frame's window looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Long,
    Start,
    Short,
    Stop,
}

pub const KINDS: [Kind; 4] = [Kind::Long, Kind::Start, Kind::Short, Kind::Stop];

/// The slopes a window can have: a sine or Kaiser-Bessel (KBD).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Sine,
    Kbd,
}

pub const SHAPES: [Shape; 2] = [Shape::Sine, Shape::Kbd];

/// The rising half of a window of `2 * n` samples.
fn slope(shape: Shape, n: usize) -> Vec<f64> {
    match shape {
        Shape::Sine => (0..n).map(|i| (std::f64::consts::PI * (i as f64 + 0.5) / (2 * n) as f64).sin()).collect(),
        Shape::Kbd => {
            let alpha = if n == FRAME { 4.0 } else { 6.0 };
            let bessel = |x: f64| {
                let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
                while term > sum * 1e-18 {
                    term *= (x / (2.0 * k)).powi(2);
                    sum += term;
                    k += 1.0;
                }
                sum
            };
            let w: Vec<f64> = (0..=n)
                .map(|i| {
                    let r = 2.0 * i as f64 / n as f64 - 1.0;
                    bessel(std::f64::consts::PI * alpha * (1.0 - r * r).max(0.0).sqrt())
                })
                .collect();
            let total: f64 = w.iter().sum();
            let mut at = 0.0;
            w[..n]
                .iter()
                .map(|x| {
                    at += x;
                    (at / total).sqrt()
                })
                .collect()
        }
    }
}

/// An orthonormal MDCT: `size` values from `2 * size` windowed samples.
struct Mdct {
    size: usize,
    fft: Arc<dyn Fft<f64>>,
    twist: Vec<Complex<f64>>,
}

impl Mdct {
    fn new(size: usize) -> Self {
        let twist = (0..size / 2)
            .map(|n| Complex::from_polar(1.0, -std::f64::consts::PI * (8 * n + 1) as f64 / (8 * size) as f64))
            .collect();
        Mdct { size, fft: FftPlanner::new().plan_fft_forward(size / 2), twist }
    }

    /// `z` holds the windowed samples.
    fn run(&self, z: &[f64], out: &mut [f64], work: &mut Work) {
        let (h, half) = (self.size, self.size / 2);
        // folded into `h` values: (-c reversed - d, a - b reversed)
        let u = |n: usize| {
            if n < half {
                -z[h + half - 1 - n] - z[h + half + n]
            } else {
                z[n - half] - z[h + half - 1 - n]
            }
        };
        let buf = &mut work.buf[..half];
        for (n, b) in buf.iter_mut().enumerate() {
            *b = Complex::new(u(2 * n), u(h - 1 - 2 * n)) * self.twist[n];
        }
        self.fft.process_with_scratch(buf, &mut work.scratch);
        let scale = (2.0 / h as f64).sqrt();
        for (k, b) in buf.iter().enumerate() {
            let y = b * self.twist[k] * scale;
            out[2 * k] = y.re;
            out[h - 1 - 2 * k] = -y.im;
        }
    }
}

pub struct Work {
    buf: Vec<Complex<f64>>,
    scratch: Vec<Complex<f64>>,
    windowed: Vec<f64>,
}

/// The transforms of AAC's frames.
pub struct Transform {
    long: Mdct,
    short: Mdct,
    slopes: [[Vec<f64>; 2]; 2],
}

impl Transform {
    pub fn get() -> &'static Transform {
        static T: OnceLock<Transform> = OnceLock::new();
        T.get_or_init(|| Transform {
            long: Mdct::new(FRAME),
            short: Mdct::new(SHORT),
            slopes: [
                [slope(Shape::Sine, FRAME), slope(Shape::Kbd, FRAME)],
                [slope(Shape::Sine, SHORT), slope(Shape::Kbd, SHORT)],
            ],
        })
    }

    pub fn work(&self) -> Work {
        let n = self.long.fft.get_inplace_scratch_len().max(self.short.fft.get_inplace_scratch_len());
        let zero = Complex::new(0.0, 0.0);
        Work { buf: vec![zero; FRAME / 2], scratch: vec![zero; n], windowed: vec![0.0; WINDOW] }
    }

    /// The 1,024 values of the frame at `x` (2,048 samples).  A short frame's are its
    /// eight windows one after the other.
    pub fn frame(&self, x: &[f64], kind: Kind, left: Shape, right: Shape, out: &mut [f64], work: &mut Work) {
        let mut z = std::mem::take(&mut work.windowed);
        let (l, r) = (left as usize, right as usize);
        if kind == Kind::Short {
            for w in 0..8 {
                let from = SHORT_FROM + SHORT * w;
                let up = &self.slopes[1][if w == 0 { l } else { r }];
                let down = &self.slopes[1][r];
                for i in 0..SHORT {
                    z[i] = x[from + i] * up[i];
                    z[SHORT + i] = x[from + SHORT + i] * down[SHORT - 1 - i];
                }
                self.short.run(&z[..2 * SHORT], &mut out[SHORT * w..SHORT * (w + 1)], work);
            }
        } else {
            if kind == Kind::Stop {
                let up = &self.slopes[1][l];
                z[..SHORT_FROM].fill(0.0);
                for i in 0..SHORT {
                    z[SHORT_FROM + i] = x[SHORT_FROM + i] * up[i];
                }
                z[SHORT_FROM + SHORT..FRAME].copy_from_slice(&x[SHORT_FROM + SHORT..FRAME]);
            } else {
                for ((z, x), w) in z.iter_mut().zip(x).zip(&self.slopes[0][l]) {
                    *z = x * w;
                }
            }
            if kind == Kind::Start {
                let down = &self.slopes[1][r];
                let from = FRAME + SHORT_FROM;
                z[FRAME..from].copy_from_slice(&x[FRAME..from]);
                for i in 0..SHORT {
                    z[from + i] = x[from + i] * down[SHORT - 1 - i];
                }
                z[from + SHORT..].fill(0.0);
            } else {
                for ((z, x), w) in z[FRAME..].iter_mut().zip(&x[FRAME..]).zip(self.slopes[0][r].iter().rev()) {
                    *z = x * w;
                }
            }
            self.long.run(&z, out, work);
        }
        work.windowed = z;
    }
}

/// The largest value AAC can store.
pub const MAX_Q: usize = 8191;

/// `q^(4/3)` and how far apart the steps are there (its log2), for every q.
pub struct Steps {
    pub power: Vec<f64>,
    apart: Vec<f64>,
}

impl Steps {
    pub fn get() -> &'static Steps {
        static S: OnceLock<Steps> = OnceLock::new();
        S.get_or_init(|| {
            let p = |q: usize| (q as f64).powf(4.0 / 3.0);
            Steps {
                power: (0..=MAX_Q).map(p).collect(),
                apart: (0..=MAX_Q).map(|q| if q == 0 { 0.0 } else { ((p(q + 1) - p(q - 1)) / 2.0).log2() }).collect(),
            }
        })
    }
}

/// The step size `2^(e/4)`.
pub fn step(e: i32) -> f64 {
    (e as f64 / 4.0).exp2()
}

/// What a band's values say about how AAC stored them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// Nothing but rounding noise.
    Zero,
    /// Every value sits on the steps of this size.  `bits`: how surprising that would be
    /// for values that were never rounded (2 to the power of -bits).
    Step {
        e: i32,
        bits: f64,
    },
    No,
}

/// Values further than this many standard deviations of the noise from a step are not on it.
pub const SIGMAS: f64 = 5.5;

/// The step size that explains the band `x` best.  `noise`: standard deviation of the values'
/// error.
pub fn fit(x: &[f64], noise: f64) -> Fit {
    let steps = Steps::get();
    let mut peak = 0.0f64;
    for v in x {
        peak = peak.max(v.abs());
    }
    let tol = SIGMAS * noise;
    if peak < tol {
        return Fit::Zero;
    }
    let mut root = [0.0f64; 128];
    let n = x.len();
    for (r, v) in root.iter_mut().zip(x) {
        let a = v.abs().sqrt();
        *r = a * a.sqrt();
    }
    let peak_root = peak.powf(0.75);
    // values that are small anyway do not speak for large steps when they are near zero
    let small = (2.0 * x.iter().map(|v| v.abs()).sum::<f64>() / n as f64).log2();
    let base = -(noise * (2.0 * std::f64::consts::PI).sqrt()).log2();
    let curve = std::f64::consts::LOG2_E / (2.0 * noise * noise);
    let mut best = Fit::No;
    let mut most = 0.0;
    let mut e = (4.0 * (peak + tol).log2()).floor() as i32;
    loop {
        let size = step(e);
        let shrink = (-3.0 * e as f64 / 16.0).exp2();
        if peak_root * shrink > MAX_Q as f64 {
            break;
        }
        let each = base + e as f64 / 4.0;
        let (mut bits, mut could) = (0.0, 0.0);
        let mut ok = true;
        for (v, r) in x.iter().zip(&root[..n]) {
            let q = (r * shrink + 0.5) as usize;
            let q = q.min(MAX_Q);
            let miss = v.abs() - steps.power[q] * size;
            let apart = if q == 0 { base + small.min(e as f64 / 4.0) } else { each + steps.apart[q] };
            could += apart;
            if miss.abs() > tol {
                ok = false;
                break;
            }
            bits += apart - miss * miss * curve;
        }
        if ok {
            if bits > most {
                most = bits;
                best = Fit::Step { e, bits };
            }
            // smaller steps are closer together, so they can only explain less
            if could < most || could <= 0.0 {
                break;
            }
        } else if each + steps.apart[((peak_root * shrink) as usize).min(MAX_Q)] < 0.0 {
            break;
        }
        e -= 1;
    }
    best
}

/// Places of a song that are looked at, and how many samples each holds: a frame's window on
/// every possible grid.
pub const PLACES: usize = 24;
pub const PLACE_LEN: usize = WINDOW + FRAME;
/// Places where every grid is tried.
const EVERY_GRID: usize = 3;
/// The bands every grid is tried with: 32 values each, 5.5 to 12 kHz at 44.1 kHz.
const TRY_BANDS: [usize; 4] = [31, 34, 37, 40];
/// Grids of each such place that are looked at in the other places too.
const CLOSER: usize = 3;
/// The grids that whole songs have: from FFmpeg and others (0), and from Apple's encoder (960).
const USUAL: [usize; 2] = [0, 960];
/// Fewer places with sound in them say nothing.
const FEWEST_PLACES: usize = 4;
/// A song was made from AAC when this share of its bands sits on AAC's steps, and at least so
/// many bands.  Songs that were not reach 2 % on their best grid, AAC 50 to 97 %.
const LEAST_SHARE: f64 = 0.1;
const FEWEST_BANDS: usize = 40;
/// A band is explained by AAC's steps when chance would do it less than once in 2^14 tries.
const SURE_BITS: f64 = 14.0;

/// AAC's traces in a song (saved with its Quality Check result: `FileResult::aac`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AacSource {
    /// The first frame starts at this sample (0 to 1,023).
    pub offset: usize,
    /// Share of the bands that sit on AAC's steps.
    pub share: f64,
    /// The first of a frame's 1,024 values that are always zero (1,024: none are).
    pub top: usize,
}

/// The standard deviation of the error that `bits` leave in every sample (and so in every
/// value), in 16-bit steps.
pub fn rounding_noise(bits: u32) -> f64 {
    (16.0 - bits.min(22) as f64).exp2() / 12f64.sqrt()
}

/// Whether a band sits on AAC's steps (None: too quiet to tell).
fn on_steps(v: &[f64], noise: f64) -> Option<bool> {
    let peak = v.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    (peak >= 12.0 * noise).then(|| matches!(fit(v, noise), Fit::Step { bits, .. } if bits > SURE_BITS))
}

/// How many bands of the frame `x` (left and right, or one channel) could be told and how
/// many of them sit on AAC's steps.
fn count_bands(x: &[Vec<f64>], noise: f64) -> (usize, usize) {
    let (mut told, mut on) = (0, 0);
    let mut mixed = [0.0; 96];
    // the lowest bands hold too few values
    for b in 8..BANDS.len() - 1 {
        let r = BANDS[b]..BANDS[b + 1];
        let mut seen: Vec<Option<bool>> = x.iter().map(|c| on_steps(&c[r.clone()], noise)).collect();
        if x.len() == 2 && !seen.contains(&Some(true)) && seen.iter().any(|s| s.is_some()) {
            // maybe stored as middle and side
            let mut mix = |sign: f64| {
                let m = &mut mixed[..r.len()];
                for ((m, a), b) in m.iter_mut().zip(&x[0][r.clone()]).zip(&x[1][r.clone()]) {
                    *m = (a + sign * b) / 2.0;
                }
                on_steps(m, noise / 2f64.sqrt())
            };
            let ms = vec![mix(1.0), mix(-1.0)];
            if ms.contains(&Some(true)) {
                seen = ms;
            }
        }
        told += seen.iter().flatten().count();
        on += seen.iter().flatten().filter(|s| **s).count();
    }
    (told, on)
}

/// Every channel's samples at one place of a song.
pub type Place = Vec<Vec<f64>>;

/// Whether files like this are looked at: the frames of other rates have other bands, and
/// those of more channels are stored in other ways.
pub fn can_tell(rate: u32, channels: u32) -> bool {
    matches!(rate, 44100 | 48000) && matches!(channels, 1 | 2)
}

/// Collects the places from a song's samples as they are decoded.
pub struct Places {
    channels: usize,
    /// Where each place starts, and what of it has come by.
    places: Vec<(u64, Place)>,
    at: u64,
}

impl Places {
    /// `len`: how many samples of each channel will come, about.
    pub fn new(channels: u32, len: u64) -> Self {
        let channels = channels.max(1) as usize;
        let last = len.saturating_sub((PLACE_LEN + FRAME) as u64) as f64;
        let mut starts: Vec<u64> = (0..PLACES)
            .map(|i| (last * (0.05 + 0.9 * i as f64 / (PLACES - 1) as f64)) as u64 / FRAME as u64 * FRAME as u64)
            .collect();
        starts.dedup();
        Places { channels, places: starts.into_iter().map(|s| (s, vec![Vec::new(); channels])).collect(), at: 0 }
    }

    /// The next samples, interleaved and left-justified as `PcmReader` gives them.
    pub fn update(&mut self, block: &[i32]) {
        let n = (block.len() / self.channels) as u64;
        for (start, place) in &mut self.places {
            let from = (*start).max(self.at);
            let to = (*start + PLACE_LEN as u64).min(self.at + n);
            for i in from..to.max(from) {
                let i = (i - self.at) as usize * self.channels;
                for (c, p) in place.iter_mut().enumerate() {
                    p.push(sample(block[i + c]));
                }
            }
        }
        self.at += n;
    }

    /// The places that were filled.
    pub fn done(self) -> Vec<Place> {
        self.places.into_iter().map(|p| p.1).filter(|p| p[0].len() == PLACE_LEN).collect()
    }
}

/// A left-justified sample in 16-bit steps.
pub fn sample(v: i32) -> f64 {
    v as f64 / 65536.0
}

/// Looks for AAC's frame grid in `places` (each `PLACE_LEN` samples of every channel, in
/// 16-bit steps, starting at a multiple of 1,024 samples).  About 15 ms for a song made from
/// AAC, 0.2 s for one that was not.
pub fn find(places: &[Place], noise: f64) -> Option<AacSource> {
    let mut search = Search {
        places: places.iter().filter(|p| p.iter().flatten().any(|v| v.abs() > 200.0 * noise)).collect(),
        noise,
        t: Transform::get(),
        work: Transform::get().work(),
    };
    if search.places.len() < FEWEST_PLACES {
        return None;
    }
    let usual: Vec<(usize, Shape)> = USUAL.iter().flat_map(|o| SHAPES.map(|s| (*o, s))).collect();
    search.best(&usual).or_else(|| {
        let likely = search.likely();
        search.best(&likely)
    })
}

struct Search<'a> {
    places: Vec<&'a Place>,
    noise: f64,
    t: &'static Transform,
    work: Work,
}

impl Search<'_> {
    /// The grids that a few bands of a few places speak for, of all 1,024.
    fn likely(&mut self) -> Vec<(usize, Shape)> {
        let mut likely = Vec::new();
        let mut values = vec![0.0; FRAME];
        for n in 0..EVERY_GRID {
            let p = self.places[(2 * n + 1) * self.places.len() / (2 * EVERY_GRID)];
            // the left channel, and what both have in common, in case that is what was stored
            let mut signals = vec![(p[0].clone(), self.noise)];
            if p.len() == 2 {
                let both = p[0].iter().zip(&p[1]).map(|(a, b)| (a + b) / 2.0).collect();
                signals.push((both, self.noise / 2f64.sqrt()));
            }
            let mut seen: Vec<(usize, usize, Shape)> = Vec::new();
            for offset in 0..FRAME {
                for shape in SHAPES {
                    let mut on = 0;
                    for (s, noise) in &signals {
                        let x = &s[offset..offset + WINDOW];
                        self.t.frame(x, Kind::Long, shape, shape, &mut values, &mut self.work);
                        let steps = |b: &&usize| on_steps(&values[BANDS[**b]..BANDS[**b + 1]], *noise) == Some(true);
                        on += TRY_BANDS.iter().filter(steps).count();
                    }
                    if on > 0 {
                        seen.push((on, offset, shape));
                    }
                }
            }
            seen.sort_by_key(|s| std::cmp::Reverse(s.0));
            for (_, offset, shape) in seen.into_iter().take(CLOSER) {
                if !likely.contains(&(offset, shape)) {
                    likely.push((offset, shape));
                }
            }
        }
        likely
    }

    /// The grid of these with the most bands on AAC's steps, if that is enough of them.
    fn best(&mut self, grids: &[(usize, Shape)]) -> Option<AacSource> {
        let mut best: Option<AacSource> = None;
        for (offset, shape) in grids {
            let (mut told, mut on, mut top) = (0, 0, 0);
            for (n, p) in self.places.iter().enumerate() {
                let x: Vec<Vec<f64>> = p
                    .iter()
                    .map(|c| {
                        let mut v = vec![0.0; FRAME];
                        self.t.frame(&c[*offset..offset + WINDOW], Kind::Long, *shape, *shape, &mut v, &mut self.work);
                        v
                    })
                    .collect();
                let (a, b) = count_bands(&x, self.noise);
                told += a;
                on += b;
                if 2 * b > a {
                    let far = |c: &Vec<f64>| c.iter().rposition(|v| v.abs() > SIGMAS * self.noise).map_or(0, |k| k + 1);
                    top = top.max(x.iter().map(far).max().unwrap_or(0));
                }
                // next to nothing in the first places: not this grid
                if n == 7 && on * 50 < told {
                    break;
                }
            }
            let share = on as f64 / told.max(1) as f64;
            if on >= FEWEST_BANDS && share >= LEAST_SHARE && best.is_none_or(|b| share > b.share) {
                let top = BANDS.iter().copied().find(|b| *b >= top).unwrap_or(FRAME);
                best = Some(AacSource { offset: *offset, share, top });
            }
        }
        best
    }
}
