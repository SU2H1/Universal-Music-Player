//! Dither (2.5): turning float samples into the integers a sound device takes.
//! The port of `realhires/dither.py`, which explains the method; both give the
//! same integers for the same samples and seed (`tests/python_dither.json`).
//!
//! * A sample becomes a fixed-point number with `FRAC_BITS` (16) bits below the
//!   output's LSB: `v = round_ties_even(clamp(x, -2, 2) * 2^(bits - 1 + 16))` (NaN: 0).
//! * The noise is SplitMix64, counter-based: its n-th number is
//!   `mix(seed + n * GAMMA)`, of which the top 16 bits are used; a sample takes two
//!   (`d = u1 + u2 - 2^16`: TPDF of ±1 LSB), in the order of the samples.
//! * TPDF: `q = floor((v + d + 2^15) / 2^16)`, clamped.
//! * Noise shaping, per channel: `u = v - 2 e1 + e2`, `q = floor((u + d + 2^15) /
//!   2^16)`, `e = q * 2^16 - u`; clamping comes after and is not fed back.

pub const OFF: &str = "Off";
pub const TPDF: &str = "TPDF";
pub const SHAPED: &str = "Noise shaping";
/// The choices of the setting `dither`.
pub const MODES: [&str; 3] = [OFF, TPDF, SHAPED];
pub const DEFAULT: &str = TPDF;

pub const FRAC_BITS: u32 = 16;
const ONE: i64 = 1 << FRAC_BITS;
const HALF: i64 = ONE >> 1;
const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const MIX1: u64 = 0xBF58_476D_1CE4_E5B9;
const MIX2: u64 = 0x94D0_49BB_1331_11EB;

/// How the samples are rounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    Off,
    #[default]
    Tpdf,
    Shaped,
}

impl Mode {
    /// A value of the setting (anything else: the default, TPDF).
    pub fn from_name(name: &str) -> Mode {
        match name {
            OFF => Mode::Off,
            SHAPED => Mode::Shaped,
            _ => Mode::Tpdf,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Off => OFF,
            Mode::Tpdf => TPDF,
            Mode::Shaped => SHAPED,
        }
    }
}

/// A value of the setting, or the default when it is not one.
pub fn clean_mode(mode: &str) -> &'static str {
    MODES.iter().copied().find(|m| *m == mode).unwrap_or(DEFAULT)
}

/// The n-th number (n = 1, 2, …) of the generator seeded with `seed`.
pub fn splitmix(n: u64, seed: u64) -> u64 {
    let mut z = seed.wrapping_add(n.wrapping_mul(GAMMA));
    z = (z ^ (z >> 30)).wrapping_mul(MIX1);
    z = (z ^ (z >> 27)).wrapping_mul(MIX2);
    z ^ (z >> 31)
}

/// A float sample as a fixed-point number of the `bits`-bit format.
pub fn fixed(x: f64, bits: u32) -> i64 {
    if x.is_nan() {
        return 0;
    }
    let scale = (1u64 << (bits - 1 + FRAC_BITS)) as f64;
    (x.clamp(-2.0, 2.0) * scale).round_ties_even() as i64
}

/// The dither of one output stream: the generator's place and, for noise
/// shaping, the last two errors of each channel.
#[derive(Clone, Debug)]
pub struct Dither {
    pub seed: u64,
    pub count: u64,
    e1: Vec<i64>,
    e2: Vec<i64>,
}

impl Dither {
    pub fn new(seed: u64, channels: usize) -> Dither {
        Dither { seed, count: 0, e1: vec![0; channels.max(1)], e2: vec![0; channels.max(1)] }
    }

    pub fn channels(&self) -> usize {
        self.e1.len()
    }

    /// `[count, e1 and e2 of channel 0, of channel 1, …]`, as Python's `Dither.state()`.
    pub fn state(&self) -> Vec<i64> {
        let mut out = vec![self.count as i64];
        for c in 0..self.e1.len() {
            out.push(self.e1[c]);
            out.push(self.e2[c]);
        }
        out
    }

    /// The TPDF dither of the next sample, in fixed point (−2^16 … 2^16 − 2).
    #[inline]
    fn noise(&mut self) -> i64 {
        let u1 = splitmix(self.count.wrapping_add(1), self.seed) >> (64 - FRAC_BITS);
        let u2 = splitmix(self.count.wrapping_add(2), self.seed) >> (64 - FRAC_BITS);
        self.count = self.count.wrapping_add(2);
        u1 as i64 + u2 as i64 - ONE
    }

    /// One sample of channel `channel` as an integer of a `bits`-bit format
    /// (`mode` Tpdf or Shaped; Off rounds like Tpdf without the noise being used).
    #[inline]
    pub fn sample(&mut self, x: f64, channel: usize, bits: u32, mode: Mode) -> i32 {
        let top = 1i64 << (bits - 1);
        let d = self.noise();
        let v = fixed(x, bits);
        let q = if mode == Mode::Shaped {
            let c = channel % self.e1.len();
            let u = v - 2 * self.e1[c] + self.e2[c];
            let q = (u + d + HALF) >> FRAC_BITS;
            self.e2[c] = self.e1[c];
            self.e1[c] = q * ONE - u;
            q
        } else {
            (v + d + HALF) >> FRAC_BITS
        };
        q.clamp(-top, top - 1) as i32
    }

    /// Interleaved samples as integers of a `bits`-bit format, dithered with `mode`.
    pub fn quantise(&mut self, samples: &[f64], bits: u32, mode: Mode) -> Vec<i32> {
        let channels = self.e1.len();
        samples.iter().enumerate().map(|(i, x)| self.sample(*x, i % channels, bits, mode)).collect()
    }
}

/// A float sample as an integer without dither: round(x * 2^(bits - 1)), halves to
/// even, clamped (as `bitperfect::int_sample`), so a file's own integers come back.
pub fn round_sample(x: f64, bits: u32) -> i32 {
    let top = (1i64 << (bits - 1)) as f64;
    let v = x * top;
    if v.is_nan() {
        return 0;
    }
    v.clamp(-top, top - 1.0).round_ties_even() as i32
}
