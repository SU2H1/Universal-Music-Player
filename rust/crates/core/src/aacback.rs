//! Reading the values that AAC stored back out of a song's samples, and writing them as AAC
//! frames again (2.61.0; `aacsource` finds the frame grid, `aacfile` makes the file).
//!
//! Nothing is encoded a second time: a new encoder would round the values once more, on other
//! steps, and lose more of the music.  In a few frames some values cannot be read back (the
//! encoder had smoothed a sudden sound with a filter that `aacsolve` does not find); those are
//! stored as finely as a frame has room for, which leaves an error far below what is heard.

use crate::aacsolve::{self as solver, Filter, Unknown};
use crate::aacsource::{
    fit, rounding_noise, step, Fit, Kind, Shape, Steps, Transform, Work, BANDS, FRAME, KINDS, MAX_Q, SHAPES,
    SHORT_BANDS, WINDOW,
};
use crate::aactables::{BOOKS, SCALEFACTORS};

/// Writes bits, the highest first.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    free: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        for i in (0..count).rev() {
            if self.free == 0 {
                self.bytes.push(0);
                self.free = 8;
            }
            self.free -= 1;
            *self.bytes.last_mut().expect("a byte was pushed") |= ((value >> i & 1) as u8) << self.free;
        }
    }
}

/// The bands of a window of this kind, and how many windows a frame of it has.
fn bands(kind: Kind) -> (&'static [usize], usize) {
    if kind == Kind::Short {
        (&SHORT_BANDS, 8)
    } else {
        (&BANDS, 1)
    }
}

/// One channel's values of a frame, or of a group of short windows, rounded: for every band
/// the step size (None: all zero) and the values.
#[derive(Clone, Debug, Default)]
struct Band {
    e: Option<i32>,
    q: Vec<i32>,
    /// How sure the step size is (0: it is not AAC's own, only fine enough).
    bits: f64,
}

/// A group of windows that share their step sizes: the first window, how many, and the bands
/// of both channels.
#[derive(Clone, Debug)]
struct Group {
    from: usize,
    windows: usize,
    bands: Vec<Vec<Band>>,
    /// Bands stored as middle and side.
    mid_side: Vec<bool>,
}

/// The frame's own values: `x` rounded to steps of `2^(e/4)`.
fn rounded(x: &[f64], e: i32) -> Vec<i32> {
    let steps = &Steps::get().power;
    let size = step(e);
    x.iter()
        .map(|v| {
            let a = v.abs() / size;
            let mut q = (a.powf(0.75).round() as usize).min(MAX_Q);
            if q > 0 && a - steps[q - 1] < steps[q] - a {
                q -= 1;
            } else if q < MAX_Q && steps[q + 1] - a < a - steps[q] {
                q += 1;
            }
            if *v < 0.0 {
                -(q as i32)
            } else {
                q as i32
            }
        })
        .collect()
}

fn valued(q: i32, e: i32) -> f64 {
    let v = Steps::get().power[q.unsigned_abs() as usize] * step(e);
    if q < 0 {
        -v
    } else {
        v
    }
}

/// `x` on the largest steps that keep its error (root mean square) under `error`.
fn fine(x: &[f64], error: f64) -> Band {
    let peak = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let power = x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64;
    if power.sqrt() <= error {
        return Band { e: None, q: vec![0; x.len()], bits: 0.0 };
    }
    let mut e = (4.0 * peak.log2()).ceil() as i32;
    loop {
        let q = rounded(x, e);
        let off = x.iter().zip(&q).map(|(v, q)| (v - valued(*q, e)).powi(2)).sum::<f64>() / x.len() as f64;
        let next = (peak / step(e - 1)).powf(0.75) > MAX_Q as f64 - 1.0;
        if off.sqrt() <= error || next {
            return Band { e: q.iter().any(|q| *q != 0).then_some(e), q, bits: 0.0 };
        }
        e -= 1;
    }
}

/// The band as AAC stored it (None: it does not sit on steps).
fn stored(x: &[f64], noise: f64) -> Option<Band> {
    match fit(x, noise) {
        Fit::Zero => Some(Band { e: None, q: vec![0; x.len()], bits: 3.0 * x.len() as f64 }),
        Fit::Step { e, bits } if bits > SURE_BITS => Some(Band { e: Some(e), q: rounded(x, e), bits }),
        _ => None,
    }
}

/// Steps that fewer bits speak for may be chance; the band then gets fine steps instead.
const SURE_BITS: f64 = 12.0;

/// Reads and writes frames of one song.
pub struct Back {
    channels: usize,
    noise: f64,
    /// Values from here on are zero in every frame.
    top: usize,
    /// Samples at least this far from zero were cut off there.
    full: f64,
    t: &'static Transform,
    work: Work,
}

/// The most tips worked out in a frame; with more, it is too far gone.
const MOST_TIPS: usize = 96;
/// About how far past full scale they may go, in 16-bit steps.
const WIDEST_TIP: f64 = 4000.0;

/// Where every band of a frame starts (and the end), and the first value that is always zero;
/// the zero values of short windows are not told apart.
fn all_bands(kind: Kind, top: usize) -> (Vec<usize>, usize) {
    if kind == Kind::Short {
        ((0..8).flat_map(|w| SHORT_BANDS[..14].iter().map(move |b| w * 128 + b)).chain([FRAME]).collect(), FRAME)
    } else {
        (BANDS.to_vec(), top)
    }
}

/// A frame's window: its kind and the slopes of its two halves.
pub type Look = (Kind, Shape, Shape);

const LOOKS: usize = 16;

fn look_number((k, l, r): Look) -> usize {
    k as usize * 4 + l as usize * 2 + r as usize
}

fn numbered(n: usize) -> Look {
    (KINDS[n / 4], SHAPES[n / 2 % 2], SHAPES[n % 2])
}

/// Whether a frame that looks like `b` can come after one that looks like `a`.
fn follows(a: Look, b: Look) -> bool {
    a.2 == b.1 && matches!(a.0, Kind::Start | Kind::Short) == matches!(b.0, Kind::Short | Kind::Stop)
}

impl Back {
    pub fn new(channels: usize, bits: u32, top: usize) -> Self {
        let t = Transform::get();
        let full = 32768.0 - (16.0 - bits as f64).exp2();
        Back { channels, noise: rounding_noise(bits), top, full, t, work: t.work() }
    }

    /// The frame's values.  Where the decoder's samples went past full scale and were cut
    /// off, the missing tips are worked out first: a single one of them blurs every value.
    fn values(&mut self, x: &[Vec<f64>], look: Look) -> Vec<Vec<f64>> {
        let v = self.plain_values(x, look);
        let cut: Vec<(usize, usize)> = x
            .iter()
            .enumerate()
            .flat_map(|(c, x)| x.iter().enumerate().filter(|(_, v)| v.abs() >= self.full).map(move |(i, _)| (c, i)))
            .collect();
        if cut.is_empty() || cut.len() > MOST_TIPS || self.top >= FRAME {
            return v;
        }
        self.with_tips(&v, &cut, look).unwrap_or(v)
    }

    /// `v` with the tips that were cut off at the samples `cut` (channel, sample) added.
    fn with_tips(&mut self, v: &[Vec<f64>], cut: &[(usize, usize)], look: Look) -> Option<Vec<Vec<f64>>> {
        let mut one = vec![0.0; WINDOW];
        let unknown: Vec<Unknown> = cut
            .iter()
            .map(|(channel, i)| {
                let mut shape = vec![0.0; FRAME];
                one[*i] = 1.0;
                self.t.frame(&one, look.0, look.1, look.2, &mut shape, &mut self.work);
                one[*i] = 0.0;
                Unknown { shapes: vec![(*channel, shape)], size: WIDEST_TIP }
            })
            .collect();
        let (edges, zero) = all_bands(look.0, self.top);
        let solved = solver::settle(v, &edges, zero, &unknown, 1.0, self.noise)?;
        let (bands, _) = bands(look.0);
        let count = |v: &[Vec<f64>]| self.group(v, bands, 0, 1, self.noise).1.iter().sum::<usize>();
        (count(&solved.values) > count(v)).then_some(solved.values)
    }

    fn plain_values(&mut self, x: &[Vec<f64>], (kind, left, right): Look) -> Vec<Vec<f64>> {
        x.iter()
            .map(|c| {
                let mut v = vec![0.0; FRAME];
                self.t.frame(c, kind, left, right, &mut v, &mut self.work);
                v
            })
            .collect()
    }

    /// How well AAC's steps explain the frame `x` when its window looks like `look`:
    /// (evidence in bits, share of the bands that could be told).
    fn evidence(&mut self, x: &[Vec<f64>], look: Look) -> (f64, f64) {
        let v = self.values(x, look);
        let (bands, windows) = bands(look.0);
        let half = self.noise / 2f64.sqrt();
        let (mut total, mut told, mut on) = (0.0, 0usize, 0usize);
        let mut mixed = [vec![0.0; 128], vec![0.0; 128]];
        for w in 0..windows {
            for b in bands.windows(2) {
                let r = w * 128 + b[0]..w * 128 + b[1];
                let bits = |f: Fit, n: usize| match f {
                    Fit::Zero => 3.0 * n as f64,
                    Fit::Step { bits, .. } => bits,
                    Fit::No => 0.0,
                };
                let n = r.len();
                let each: Vec<f64> = v.iter().map(|c| bits(fit(&c[r.clone()], self.noise), n)).collect();
                let mut got: f64 = each.iter().sum();
                let mut hits = each.iter().filter(|b| **b > 10.0).count();
                if v.len() == 2 && hits < 2 {
                    for i in 0..n {
                        let (a, b) = (v[0][r.start + i], v[1][r.start + i]);
                        mixed[0][i] = (a + b) / 2.0;
                        mixed[1][i] = (a - b) / 2.0;
                    }
                    let ms: Vec<f64> = mixed.iter().map(|m| bits(fit(&m[..n], half), n)).collect();
                    if ms.iter().sum::<f64>() > got {
                        got = ms.iter().sum();
                        hits = ms.iter().filter(|b| **b > 10.0).count();
                    }
                }
                total += got;
                told += v.len();
                on += hits;
            }
        }
        (total, on as f64 / told.max(1) as f64)
    }
}

/// For every look, how well AAC's steps explain a frame then (in bits).
pub type Evidence = [f64; LOOKS];

/// A look that explains this share of a frame's bands is the right one; a wrong one explains
/// next to none but the silent ones.
const CLEAR: f64 = 0.45;

impl Back {
    /// The evidence of `frames` that follow each other.
    pub fn look_at(&mut self, frames: impl Iterator<Item = Vec<Vec<f64>>>) -> Vec<Evidence> {
        let mut slope = Shape::Sine;
        frames
            .map(|x| {
                // most frames are long ones with the slopes of the one before
                let likely = (Kind::Long, slope, slope);
                let (bits, share) = self.evidence(&x, likely);
                let mut own = [0.0; LOOKS];
                own[look_number(likely)] = bits;
                if share <= CLEAR {
                    for (n, o) in own.iter_mut().enumerate().filter(|(n, _)| *n != look_number(likely)) {
                        *o = self.evidence(&x, numbered(n)).0;
                    }
                    slope = numbered(best(&own)).2;
                }
                own
            })
            .collect()
    }
}

/// The number of the largest value.
fn best(values: &[f64]) -> usize {
    (0..values.len()).max_by(|a, b| values[*a].total_cmp(&values[*b])).unwrap_or(0)
}

/// How the window of every frame looks: the looks with the most evidence together that can
/// follow each other.
pub fn looks(evidence: &[Evidence]) -> Vec<Look> {
    // for every frame and look: the most evidence of a way there, and the look before it
    let mut ways: Vec<(Evidence, [u8; LOOKS])> = Vec::with_capacity(evidence.len());
    for own in evidence {
        let mut way = (*own, [0u8; LOOKS]);
        if let Some((before, _)) = ways.last() {
            for n in 0..LOOKS {
                let from = (0..LOOKS)
                    .filter(|m| follows(numbered(*m), numbered(n)))
                    .max_by(|a, b| before[*a].total_cmp(&before[*b]))
                    .expect("every look has one that it can follow");
                way.0[n] += before[from];
                way.1[n] = from as u8;
            }
        }
        ways.push(way);
    }
    let mut at = ways.last().map_or(0, |w| best(&w.0));
    let mut looks: Vec<Look> = ways
        .iter()
        .rev()
        .map(|w| {
            let here = numbered(at);
            at = w.1[at] as usize;
            here
        })
        .collect();
    looks.reverse();
    looks
}

/// The bands of each channel in a frame, when no short windows share theirs.
pub fn most_bands(look: Look) -> usize {
    let (bands, windows) = bands(look.0);
    (bands.len() - 1) * windows
}

/// The most bits a frame may take for each channel.
const MOST_BITS: usize = 6144;
/// A step of `2^(e/4)` is the scale factor `e` + this (long and short windows).
const LONG_SCALE: i32 = 122;
const SHORT_SCALE: i32 = 116;
/// The largest difference between two scale factors in a row.
const MOST_CHANGE: i32 = 60;

/// The bands that filters (TNS) may reach up to, in long and short windows.
const SHAPED_LONG: usize = 42;
const SHAPED_SHORT: usize = 14;

/// A filter must show AAC's steps in this many more bands.
const FEWEST_BETTER: usize = 3;

/// A filter over the bands from `from` up.
#[derive(Clone, Debug)]
struct Shaped {
    from: usize,
    filter: Filter,
}

/// A frame written as AAC.
pub struct Frame {
    pub bytes: Vec<u8>,
    /// Its bands, and those of them whose stored values were found.
    pub bands: usize,
    pub found: usize,
}

impl Back {
    /// One band of a group: what AAC stored of both channels, else fine enough values.
    /// Returns it with whether it is stored as middle and side, and how many of the channels
    /// were found.
    fn band(&self, x: &[Vec<f64>], error: f64) -> (Vec<Band>, bool, usize) {
        let plain: Vec<Option<Band>> = x.iter().map(|c| stored(c, self.noise)).collect();
        let sum = |b: &[Option<Band>]| b.iter().flatten().map(|b| b.bits).sum::<f64>();
        let hits = |b: &[Option<Band>]| b.iter().flatten().count();
        let mut chosen = (plain, false);
        let mut mixed = Vec::new();
        if x.len() == 2 {
            let half = 2f64.sqrt();
            mixed =
                [1.0, -1.0].iter().map(|s| x[0].iter().zip(&x[1]).map(|(a, b)| (a + s * b) / 2.0).collect()).collect();
            let ms: Vec<Option<Band>> = mixed.iter().map(|c: &Vec<f64>| stored(c, self.noise / half)).collect();
            if (hits(&ms), sum(&ms)) > (hits(&chosen.0), sum(&chosen.0)) {
                chosen = (ms, true);
            }
        }
        let found = hits(&chosen.0);
        let (of, error) = if chosen.1 { (&mixed[..], error / 2f64.sqrt()) } else { (x, error) };
        (chosen.0.into_iter().zip(of).map(|(b, x)| b.unwrap_or_else(|| fine(x, error))).collect(), chosen.1, found)
    }

    fn group(&self, v: &[Vec<f64>], bands: &[usize], from: usize, windows: usize, error: f64) -> (Group, Vec<usize>) {
        let mut g = Group { from, windows, bands: vec![Vec::new(); v.len()], mid_side: Vec::new() };
        let mut found = Vec::new();
        for b in bands.windows(2) {
            let x: Vec<Vec<f64>> = v
                .iter()
                .map(|c| {
                    (from..from + windows).flat_map(|w| c[w * 128 + b[0]..w * 128 + b[1]].iter().copied()).collect()
                })
                .collect();
            let (each, ms, n) = self.band(&x, error);
            for (c, b) in each.into_iter().enumerate() {
                g.bands[c].push(b);
            }
            g.mid_side.push(ms);
            found.push(n);
        }
        (g, found)
    }

    fn groups(&self, v: &[Vec<f64>], kind: Kind, error: f64) -> (Vec<Group>, usize) {
        let (bands, windows) = bands(kind);
        let mut groups: Vec<(Group, Vec<usize>)> = vec![self.group(v, bands, 0, 1, error)];
        for w in 1..windows {
            let one = self.group(v, bands, w, 1, error);
            // windows that share their step sizes belong together
            let last = groups.last().expect("the first group");
            let both = self.group(v, bands, last.0.from, last.0.windows + 1, error);
            let fits = both.1.iter().zip(&last.1).zip(&one.1).all(|((b, l), o)| b >= l.min(o));
            if fits {
                *groups.last_mut().expect("the first group") = both;
            } else {
                groups.push(one);
            }
        }
        let found = groups.iter().flat_map(|g| &g.1).sum();
        (groups.into_iter().map(|g| g.0).collect(), found)
    }

    /// Undoes the filters (TNS) of the frame's windows in `v`, where bands sit on no steps
    /// because of them.  Returns them for every window and channel, each with its first band.
    fn unshaped(&self, v: &mut [Vec<f64>], kind: Kind) -> Vec<Vec<Option<Shaped>>> {
        let (bands, windows) = bands(kind);
        let (last, order) = if windows > 1 { (SHAPED_SHORT, 7) } else { (SHAPED_LONG, 12) };
        (0..windows)
            .map(|w| {
                let none = vec![None; v.len()];
                let of = |v: &[Vec<f64>], b: usize| -> Vec<Vec<f64>> {
                    v.iter().map(|c| c[w * 128 + bands[b]..w * 128 + bands[b + 1]].to_vec()).collect()
                };
                let was: Vec<usize> = (0..last).map(|b| self.band(&of(v, b), self.noise).2).collect();
                let missing: Vec<bool> = was.iter().map(|n| *n < v.len()).collect();
                // (filters leave the lowest bands alone: where those sit on no steps either, the
                // frame is not AAC's or too blurred, and looking for one would take long)
                let first =
                    (0..last - 3).find(|b| missing[*b..*b + 4].iter().filter(|m| **m).count() >= 3 && missing[*b]);
                let Some(from) = first.filter(|b| *b > 0) else { return none };
                let stretch = |v: &[Vec<f64>], from: usize| -> (Vec<Vec<f64>>, Vec<usize>) {
                    let r = w * 128 + bands[from]..w * 128 + bands[last];
                    (
                        v.iter().map(|c| c[r.clone()].to_vec()).collect(),
                        bands[from..=last].iter().map(|b| b - bands[from]).collect(),
                    )
                };
                let (y, edges) = stretch(v, from);
                let Some(filters) = solver::filters(&y, &edges, order, self.noise) else { return none };
                let filters: Vec<Option<Filter>> =
                    filters.into_iter().map(|f| f.filter(|f| !f.coefs.is_empty())).collect();
                // the first band may have looked right by chance, or wrong for another reason
                let before: usize = was.iter().sum();
                let mut best = (before + FEWEST_BETTER, from, None);
                for from in from.saturating_sub(4)..(from + 4).min(last) {
                    let (y, _) = stretch(v, from);
                    let x: Vec<Vec<f64>> = y
                        .iter()
                        .zip(&filters)
                        .map(|(y, f)| f.as_ref().map_or_else(|| y.clone(), |f| f.undo(y)))
                        .collect();
                    let mut now = v.to_vec();
                    for (n, x) in now.iter_mut().zip(&x) {
                        n[w * 128 + bands[from]..w * 128 + bands[last]].copy_from_slice(x);
                    }
                    let found = (0..last).map(|b| self.band(&of(&now, b), self.noise).2).sum();
                    if found > best.0 {
                        best = (found, from, Some(x));
                    }
                }
                let Some(x) = best.2 else { return none };
                for (n, x) in v.iter_mut().zip(&x) {
                    n[w * 128 + bands[best.1]..w * 128 + bands[last]].copy_from_slice(x);
                }
                filters.into_iter().map(|f| f.map(|filter| Shaped { from: best.1, filter })).collect()
            })
            .collect()
    }

    /// The frame `x`, written as AAC.
    pub fn write(&mut self, x: &[Vec<f64>], look: Look) -> Frame {
        let mut v = self.values(x, look);
        let mut error = self.noise;
        let shaped = self.unshaped(&mut v, look.0);
        loop {
            let (mut groups, found) = self.groups(&v, look.0, error);
            keep_changes_small(&mut groups, &v, look.0);
            let bytes = frame_bytes(&groups, look, &shaped);
            let all: usize = groups.iter().map(|g| g.bands.iter().map(|b| b.len()).sum::<usize>()).sum();
            let over = (bytes.len() * 8) as f64 - (MOST_BITS * self.channels) as f64;
            if over <= 0.0 || found == all || error > 1000.0 * self.noise {
                return Frame { bytes, bands: all, found };
            }
            // (twice the error halves the numbers, which takes at most 2 bits from each)
            error *= (over / (2 * FRAME * self.channels) as f64).exp2().max(1.25);
        }
    }
}

/// Step sizes are written as changes of at most `MOST_CHANGE` from band to band, also from one
/// group to the next.  Where one is too large, the smaller steps are made larger, which is
/// always fine enough.
fn keep_changes_small(groups: &mut [Group], v: &[Vec<f64>], kind: Kind) {
    let (bands, _) = bands(kind);
    for c in 0..v.len() {
        let mut order: Vec<(usize, usize)> =
            (0..groups.len()).flat_map(|g| (0..bands.len() - 1).map(move |b| (g, b))).collect();
        for _ in 0..2 {
            let mut last: Option<i32> = None;
            for (g, b) in order.iter().copied() {
                let g = &mut groups[g];
                let Some(e) = g.bands[c][b].e else { continue };
                let least = last.map_or(e, |l| l - MOST_CHANGE);
                if e < least {
                    let x: Vec<f64> = (g.from..g.from + g.windows)
                        .flat_map(|w| {
                            let r = w * 128 + bands[b]..w * 128 + bands[b + 1];
                            r.map(|i| match (g.mid_side[b], c) {
                                (false, _) => v[c][i],
                                (true, 0) => (v[0][i] + v[1][i]) / 2.0,
                                (true, _) => (v[0][i] - v[1][i]) / 2.0,
                            })
                        })
                        .collect();
                    let q = rounded(&x, least);
                    let e = q.iter().any(|q| *q != 0).then_some(least);
                    g.bands[c][b] = Band { e, q, bits: 0.0 };
                    last = e.or(last);
                } else {
                    last = Some(e);
                }
            }
            order.reverse();
        }
    }
}

/// The largest value each codebook holds, its values per code word, and whether it holds
/// their signs.
const BOOK: [(i32, usize, bool); 11] = [
    (1, 4, true),
    (1, 4, true),
    (2, 4, false),
    (2, 4, false),
    (4, 2, true),
    (4, 2, true),
    (7, 2, false),
    (7, 2, false),
    (12, 2, false),
    (12, 2, false),
    (MAX_Q as i32, 2, false),
];

/// Writes the values `q` with codebook `book` (1 to 11), or only counts the bits.
fn spell(q: &[i32], book: usize, out: Option<&mut Bits>) -> usize {
    let (most, each, signed) = BOOK[book - 1];
    let (codes, lengths) = BOOKS[book - 1];
    let mut count = 0;
    let mut out = out;
    let mut put = |v: u32, n: u32| {
        count += n as usize;
        if let Some(o) = out.as_mut() {
            o.put(v, n);
        }
    };
    for part in q.chunks_exact(each) {
        let mut at = 0usize;
        for v in part {
            at = if signed {
                at * (2 * most + 1) as usize + (v + most) as usize
            } else if book == 11 {
                at * 17 + v.unsigned_abs().min(16) as usize
            } else {
                at * (most + 1) as usize + v.unsigned_abs() as usize
            };
        }
        put(codes[at], lengths[at] as u32);
        if !signed {
            for v in part.iter().filter(|v| **v != 0) {
                put((*v < 0) as u32, 1);
            }
        }
        if book == 11 {
            for a in part.iter().map(|v| v.unsigned_abs()).filter(|a| *a >= 16) {
                let more = a.ilog2() - 4;
                put((1 << (more + 1)) - 2, more + 1);
                put(a - (1 << (more + 4)), more + 4);
            }
        }
    }
    count
}

/// The codebook of every band (0: all zero) that takes the fewest bits together.
fn books(bands: &[Band], short: bool) -> Vec<usize> {
    const NO: usize = usize::MAX / 4;
    let head = if short { 7 } else { 9 };
    let mut ways: Vec<[(usize, usize); 12]> = Vec::with_capacity(bands.len());
    for b in bands {
        let peak = b.q.iter().map(|q| q.abs()).max().unwrap_or(0);
        let mut row = [(NO, 0); 12];
        for (book, way) in row.iter_mut().enumerate() {
            let own = match book {
                0 if peak == 0 => 0,
                0 => continue,
                _ if BOOK[book - 1].0 < peak => continue,
                // a band of zeros between others: no scale factor of its own is known
                _ if peak == 0 => continue,
                _ => spell(&b.q, book, None),
            };
            *way = match ways.last() {
                None => (own + head, 0),
                Some(before) => (0..12)
                    .map(|m| (before[m].0 + own + if m == book { 0 } else { head }, m))
                    .min()
                    .expect("twelve ways"),
            };
        }
        ways.push(row);
    }
    let Some(last) = ways.last() else { return Vec::new() };
    let mut at = (0..12).min_by_key(|m| last[*m].0).unwrap_or(0);
    let mut books: Vec<usize> = ways
        .iter()
        .rev()
        .map(|w| {
            let here = at;
            at = w[at].1;
            here
        })
        .collect();
    books.reverse();
    books
}

fn frame_bytes(groups: &[Group], look: Look, shaped: &[Vec<Option<Shaped>>]) -> Vec<u8> {
    let short = look.0 == Kind::Short;
    let channels = groups[0].bands.len();
    let used = groups
        .iter()
        .flat_map(|g| &g.bands)
        .filter_map(|b| b.iter().rposition(|b| b.e.is_some()))
        .max()
        .map_or(0, |b| b + 1);
    // a filter reaches as far as the bands do
    let used = if shaped.iter().flatten().any(|s| s.is_some()) {
        used.max(if short { SHAPED_SHORT } else { SHAPED_LONG })
    } else {
        used
    };
    let mut o = Bits::default();
    let info = |o: &mut Bits| {
        o.put(0, 1);
        o.put(look.0 as u32, 2);
        o.put(look.2 as u32, 1);
        if short {
            o.put(used as u32, 4);
            // a set bit: the window belongs to the group of the one before it
            for w in 1..8 {
                o.put(!groups.iter().any(|g| g.from == w) as u32, 1);
            }
        } else {
            o.put(used as u32, 6);
            o.put(0, 1);
        }
    };
    if channels == 2 {
        o.put(1, 3);
        o.put(0, 4);
        o.put(1, 1);
        info(&mut o);
        let any = groups.iter().any(|g| g.mid_side[..used].contains(&true));
        o.put(any as u32, 2);
        if any {
            for g in groups {
                for ms in &g.mid_side[..used] {
                    o.put(*ms as u32, 1);
                }
            }
        }
    } else {
        o.put(0, 3);
        o.put(0, 4);
    }
    for c in 0..channels {
        let scale = if short { SHORT_SCALE } else { LONG_SCALE };
        let books: Vec<Vec<usize>> = groups.iter().map(|g| books(&g.bands[c][..used], short)).collect();
        let sizes: Vec<i32> = groups.iter().flat_map(|g| g.bands[c][..used].iter().filter_map(|b| b.e)).collect();
        let first = sizes.first().map_or(100, |e| e + scale).clamp(0, 255);
        o.put(first as u32, 8);
        if channels == 1 {
            info(&mut o);
        }
        let (length, most) = if short { (3, 7) } else { (5, 31) };
        for b in &books {
            let mut from = 0;
            while from < b.len() {
                let mut n = b[from..].iter().take_while(|x| **x == b[from]).count();
                o.put(b[from] as u32, 4);
                from += n;
                while n >= most {
                    o.put(most as u32, length);
                    n -= most;
                }
                o.put(n as u32, length);
            }
        }
        let mut last = first;
        for e in sizes {
            let s = (e + scale).clamp(0, 255);
            let at = (s - last + MOST_CHANGE).clamp(0, 2 * MOST_CHANGE) as usize;
            o.put(SCALEFACTORS.0[at], SCALEFACTORS.1[at] as u32);
            last = s;
        }
        o.put(0, 1);
        let any = shaped.iter().any(|w| w[c].is_some());
        o.put(any as u32, 1);
        for s in shaped.iter().filter(|_| any).map(|w| &w[c]) {
            let (count, length, order) = if short { (1, 4, 3) } else { (2, 6, 5) };
            o.put(s.is_some() as u32, count);
            if let Some(s) = s {
                let all = if short { SHORT_BANDS.len() } else { BANDS.len() } - 1;
                o.put(1, 1);
                o.put((all - s.from) as u32, length);
                o.put(s.filter.coefs.len() as u32, order);
                o.put(s.filter.down as u32, 1);
                o.put(0, 1);
                for q in &s.filter.coefs {
                    o.put((*q & 15) as u32, 4);
                }
            }
        }
        o.put(0, 1);
        for (g, books) in groups.iter().zip(&books) {
            for (b, book) in g.bands[c].iter().zip(books).filter(|(_, book)| **book > 0) {
                spell(&b.q, *book, Some(&mut o));
            }
        }
    }
    o.put(7, 3);
    o.bytes
}
