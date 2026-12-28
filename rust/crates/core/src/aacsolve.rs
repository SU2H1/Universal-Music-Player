//! Working out what blurs an AAC frame's values.
//!
//! Two things take a frame's values off AAC's steps: samples that the decoder cut off at full
//! scale (their missing tips spread over every value), and the filter (TNS) that some frames
//! went through before their values were rounded.  Both add a few unknown numbers times known
//! shapes to the values.  Least squares gives a first idea of those numbers; every band that
//! then shows AAC's steps tells its values exactly, which narrows the numbers down for the
//! next band, until everything fits.

use crate::aacsource::{fit, step, Fit, Steps};

/// An unknown number: it adds itself times each of the `shapes` to the values of that channel.
pub struct Unknown {
    pub shapes: Vec<(usize, Vec<f64>)>,
    /// About how large it can be.
    pub size: f64,
}

/// Bits that must speak for a band's steps before its values count as known.
const SURE_BITS: f64 = 18.0;
const ROUNDS: usize = 16;
/// How much an equation counts that only says about how large a value is.  Encoders round their
/// filters, so what one leaves is not always as small as it could be.
const GUESSES: [f64; 2] = [1.0, 0.2];

/// How near to whole numbers a filter's coefficients come out when nothing else is unsure.
const WHOLE: f64 = 0.04;

/// The lower triangle L of `a` = L * L turned (None: not possible).
fn cholesky(a: &[f64], n: usize) -> Option<Vec<f64>> {
    let mut l = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            let sum =
                a[i * n + j] - l[i * n..i * n + j].iter().zip(&l[j * n..j * n + j]).map(|(a, b)| a * b).sum::<f64>();
            if i == j {
                if sum <= 0.0 {
                    return None;
                }
                l[i * n + i] = sum.sqrt();
            } else {
                l[i * n + j] = sum / l[j * n + j];
            }
        }
    }
    Some(l)
}

/// y of L * y = b.
fn forward(l: &[f64], b: &[f64], y: &mut [f64]) {
    let n = b.len();
    for i in 0..n {
        let (done, rest) = y.split_at_mut(i);
        rest[0] = (b[i] - l[i * n..i * n + i].iter().zip(done.iter()).map(|(a, b)| a * b).sum::<f64>()) / l[i * n + i];
    }
}

/// x of L * L turned * x = b.
fn solve(l: &[f64], b: &[f64]) -> Vec<f64> {
    let n = b.len();
    let mut x = vec![0.0; n];
    forward(l, b, &mut x);
    for i in (0..n).rev() {
        x[i] = (x[i] - (i + 1..n).map(|k| l[k * n + i] * x[k]).sum::<f64>()) / l[i * n + i];
    }
    x
}

/// A band of both channels (or the only one) as it is stored: plain, or as middle and side.
#[derive(Clone)]
struct Known {
    mixed: bool,
    /// The values, where a channel's (or the middle's or side's) are known.
    values: Vec<Option<Vec<f64>>>,
}

/// How channel `c`, or the middle (0) and side (1), is made of the channels.
fn parts(channels: usize, mixed: bool, c: usize) -> [f64; 2] {
    match (channels, mixed, c) {
        (_, true, 0) => [0.5, 0.5],
        (_, true, _) => [0.5, -0.5],
        (_, _, 0) => [1.0, 0.0],
        _ => [0.0, 1.0],
    }
}

/// What was found out: the unknown numbers, and the values without them.
pub struct Solved {
    pub numbers: Vec<f64>,
    pub values: Vec<Vec<f64>>,
    /// How many of the channels' bands show AAC's steps.
    pub known: usize,
}

/// Finds the `unknown` numbers.  `x`: the blurred values of every channel, `edges`: where their
/// bands start, and the end; values from `zero` on are zero.
pub fn settle(
    x: &[Vec<f64>],
    edges: &[usize],
    zero: usize,
    unknown: &[Unknown],
    guess: f64,
    noise: f64,
) -> Option<Solved> {
    let n = unknown.len();
    let channels = x.len();
    let bands = edges.len() - 1;
    let mut now: Vec<Vec<f64>> = x.to_vec();
    let mut numbers = vec![0.0; n];
    let mut known: Vec<Option<Known>> = vec![None; bands];
    let ways: &[bool] = if channels == 2 { &[false, true] } else { &[false] };
    let own = |mixed: bool| if mixed { noise / 2f64.sqrt() } else { noise };
    let blend = |x: &[Vec<f64>], mixed: bool, c: usize, k: usize| {
        let p = parts(channels, mixed, c);
        (0..channels).map(|c| p[c] * x[c][k]).sum::<f64>()
    };
    let row_of = |mixed: bool, c: usize, k: usize, row: &mut [f64]| {
        let p = parts(channels, mixed, c);
        for (r, u) in row.iter_mut().zip(unknown) {
            *r = u.shapes.iter().map(|(c, s)| p[*c] * s[k]).sum();
        }
    };
    let mut row = vec![0.0; n];
    let mut spread = vec![0.0; n];
    let mut before = usize::MAX;
    for round in 0..ROUNDS {
        // every value is an equation: known exactly, or about as large as its band
        let mut square = vec![0.0; n * n];
        let mut right = vec![0.0; n];
        for (i, u) in unknown.iter().enumerate() {
            square[i * n + i] = u.size.powi(-2);
        }
        for b in 0..bands {
            let r = edges[b]..edges[b + 1];
            let power = |mixed: bool, c: usize| {
                r.clone().map(|k| blend(&now, mixed, c, k).powi(2)).sum::<f64>() / r.len() as f64 + own(mixed).powi(2)
            };
            let mixed = match &known[b] {
                Some(k) => k.mixed,
                None => channels == 2 && power(true, 0) * power(true, 1) * 4.0 < power(false, 0) * power(false, 1),
            };
            for c in 0..channels {
                let want = known[b].as_ref().and_then(|k| k.values[c].as_ref());
                let weight =
                    if want.is_some() || edges[b] >= zero { own(mixed).powi(-2) } else { guess / power(mixed, c) };
                for k in r.clone() {
                    row_of(mixed, c, k, &mut row);
                    let miss = want.map_or(0.0, |w| w[k - r.start]) - blend(x, mixed, c, k);
                    for i in 0..n {
                        if row[i] != 0.0 {
                            let w = weight * row[i];
                            right[i] += w * miss;
                            for (s, a) in square[i * n..i * n + i + 1].iter_mut().zip(&row) {
                                *s += w * a;
                            }
                        }
                    }
                }
            }
        }
        let root = cholesky(&square, n)?;
        numbers = solve(&root, &right);
        for (c, now) in now.iter_mut().enumerate() {
            now.copy_from_slice(&x[c]);
            for (u, a) in unknown.iter().zip(&numbers) {
                for (_, shape) in u.shapes.iter().filter(|(of, _)| *of == c) {
                    for (v, s) in now.iter_mut().zip(shape) {
                        *v += a * s;
                    }
                }
            }
        }
        // the first rounds only find out how loud what is left of each band is
        if round < 3 {
            continue;
        }
        let mut count = 0;
        for b in (0..bands).filter(|b| edges[*b] < zero) {
            let r = edges[b]..edges[b + 1];
            let mut best = (0.0, None);
            for mixed in ways {
                let mut bits = 0.0;
                let values: Vec<Option<Vec<f64>>> = (0..channels)
                    .map(|c| {
                        let unsure = r
                            .clone()
                            .map(|k| {
                                row_of(*mixed, c, k, &mut row);
                                forward(&root, &row, &mut spread);
                                spread.iter().map(|s| s * s).sum::<f64>()
                            })
                            .sum::<f64>()
                            / r.len() as f64;
                        let v: Vec<f64> = r.clone().map(|k| blend(&now, *mixed, c, k)).collect();
                        match fit(&v, (own(*mixed).powi(2) + unsure).sqrt()) {
                            Fit::Step { e, bits: b } if b > SURE_BITS => {
                                bits += b;
                                Some(v.iter().map(|v| nearest(*v, e)).collect())
                            }
                            _ => None,
                        }
                    })
                    .collect();
                if bits > best.0 {
                    best = (bits, Some(Known { mixed: *mixed, values }));
                }
            }
            count += best.1.as_ref().map_or(0, |k| k.values.iter().flatten().count());
            known[b] = best.1;
        }
        if count == before {
            break;
        }
        before = count;
    }
    Some(Solved { numbers, values: now, known: if before == usize::MAX { 0 } else { before } })
}

/// The value AAC can store with steps of `2^(e/4)` that is nearest to `v`.
fn nearest(v: f64, e: i32) -> f64 {
    let power = &Steps::get().power;
    let a = v.abs() / step(e);
    let q = (a.powf(0.75).round() as usize).clamp(1, power.len() - 2);
    let near = [q - 1, q, q + 1].into_iter().map(|q| power[q]).min_by(|x, y| (x - a).abs().total_cmp(&(y - a).abs()));
    near.unwrap_or(0.0) * step(e) * v.signum()
}

/// A filter (TNS): whether it runs from the top down, and its coefficients as AAC writes them
/// (-8 to 7).
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub down: bool,
    pub coefs: Vec<i32>,
}

/// The weights of the values before each one that make the filter with these coefficients (the
/// standard's `lpc`, without its first 1).
fn weights(coefs: &[i32]) -> Vec<f64> {
    let mut a: Vec<f64> = Vec::new();
    for q in coefs {
        let k = (*q as f64 * std::f64::consts::FRAC_PI_2 / if *q >= 0 { 7.5 } else { 8.5 }).sin();
        let mut b: Vec<f64> = (0..a.len()).map(|i| a[i] + k * a[a.len() - 1 - i]).collect();
        b.push(k);
        a = b;
    }
    a
}

/// The reverse: the coefficients of the filter with these weights, before rounding.
fn coefficients(weights: &[f64]) -> Vec<f64> {
    let mut a = weights.to_vec();
    let mut q = vec![0.0; a.len()];
    while let Some(k) = a.pop() {
        let k = k.clamp(-0.9999, 0.9999);
        let n = a.len();
        q[n] = k.asin() / std::f64::consts::FRAC_PI_2 * if k >= 0.0 { 7.5 } else { 8.5 };
        a = (0..n).map(|i| (a[i] - k * a[n - 1 - i]) / (1.0 - k * k)).collect();
    }
    q
}

/// `y` moved `by` values along the filter's way.
fn moved(y: &[f64], by: usize, down: bool) -> Vec<f64> {
    let n = y.len();
    (0..n)
        .map(|k| match down {
            false if k >= by => y[k - by],
            true if k + by < n => y[k + by],
            _ => 0.0,
        })
        .collect()
}

impl Filter {
    /// The filter with coefficients nearest to these weights (None: that is none).
    fn near(numbers: &[f64], down: bool) -> Option<Filter> {
        let mut coefs: Vec<i32> = coefficients(numbers).iter().map(|q| q.round().clamp(-8.0, 7.0) as i32).collect();
        while coefs.last() == Some(&0) {
            coefs.pop();
        }
        (!coefs.is_empty()).then_some(Filter { down, coefs })
    }

    /// The values as they were before the decoder's filter ran over `y`.
    pub fn undo(&self, y: &[f64]) -> Vec<f64> {
        let mut x = y.to_vec();
        for (i, a) in weights(&self.coefs).iter().enumerate() {
            for (x, y) in x.iter_mut().zip(moved(y, i + 1, self.down)) {
                *x += a * y;
            }
        }
        x
    }
}

/// The other channel's filter when that of channel `done` is known, and how many bands then
/// show AAC's steps.
fn other(
    y: &[Vec<f64>],
    edges: &[usize],
    order: usize,
    noise: f64,
    done: usize,
    filter: Option<&Filter>,
    down: bool,
) -> Option<(usize, Option<Filter>)> {
    let mut y = y.to_vec();
    if let Some(f) = filter {
        y[done] = f.undo(&y[done]);
    }
    let unknown: Vec<Unknown> =
        (1..=order).map(|by| Unknown { shapes: vec![(1 - done, moved(&y[1 - done], by, down))], size: 10.0 }).collect();
    let solved = GUESSES.iter().filter_map(|guess| settle(&y, edges, usize::MAX, &unknown, *guess, noise));
    solved.max_by_key(|s| s.known).map(|s| (s.known, Filter::near(&s.numbers, down)))
}

/// The filters (one per channel, None: it has none) that bring the values `y` of a stretch of
/// bands back onto AAC's steps.
pub fn filters(y: &[Vec<f64>], edges: &[usize], order: usize, noise: f64) -> Option<Vec<Option<Filter>>> {
    let bands = y.len() * (edges.len() - 1);
    let mut best: Option<(usize, Vec<Option<Filter>>)> = None;
    for guess in GUESSES {
        for down in [false, true] {
            for shared in [true, false] {
                if shared && y.len() < 2 {
                    continue;
                }
                let shape = |c: usize, by: usize| (c, moved(&y[c], by, down));
                let unknown: Vec<Unknown> = if shared {
                    (1..=order).map(|by| Unknown { shapes: vec![shape(0, by), shape(1, by)], size: 10.0 }).collect()
                } else {
                    let each = (0..y.len()).flat_map(|c| (1..=order).map(move |by| (c, by)));
                    each.map(|(c, by)| Unknown { shapes: vec![shape(c, by)], size: 10.0 }).collect()
                };
                let Some(s) = settle(y, edges, usize::MAX, &unknown, guess, noise) else { continue };
                let mut filters: Vec<Option<Filter>> = s.numbers.chunks(order).map(|n| Filter::near(n, down)).collect();
                if shared {
                    filters.push(filters[0].clone());
                }
                let mut found = (s.known, filters);
                // a channel whose filter came out whole is done, which leaves only the other one's
                if !shared && y.len() == 2 {
                    let whole = |c: usize| {
                        let q = coefficients(&s.numbers[c * order..(c + 1) * order]);
                        q.iter().all(|q| (q - q.round()).abs() < WHOLE)
                    };
                    if let (1.., [a, b]) = (s.known, [whole(0), whole(1)]) {
                        if a != b {
                            let done = b as usize;
                            if let Some((n, f)) = other(y, edges, order, noise, done, found.1[done].as_ref(), down) {
                                if n > found.0 {
                                    found.0 = n;
                                    found.1[1 - done] = f;
                                }
                            }
                        }
                    }
                }
                if found.0 > best.as_ref().map_or(0, |b| b.0) {
                    let enough = found.0 * 10 > bands * 8;
                    best = Some(found);
                    if enough {
                        return best.map(|b| b.1);
                    }
                }
            }
        }
    }
    // the loudest hint is not always near enough: then the filters around the best guess one by one
    let shown = best.as_ref().map_or(0, |b| b.0);
    search(y, edges, order, noise).filter(|f| f.0 > shown).or(best).map(|b| b.1)
}

/// How many of the possible filters nearest to the best guess are tried.
const NEAREST: usize = 400;
/// The bands they are tried on, and the bits that must speak for the steps in one of them.
const TEST_BANDS: usize = 4;
const TEST_BITS: f64 = 30.0;
/// A band shows AAC's steps when this many bits speak for it.
const SHOWN_BITS: f64 = 12.0;
/// The variance that an encoder's rounding adds to a filter's coefficients.
const ROUNDING: f64 = 0.09;

/// The filters nearest to the best least-squares fit of `signals`, which share one filter; the
/// nearest first.
fn near(signals: &[Vec<f64>], edges: &[usize], order: usize, down: bool) -> Vec<Filter> {
    let shapes: Vec<Vec<Vec<f64>>> =
        signals.iter().map(|y| (1..=order).map(|by| moved(y, by, down)).collect()).collect();
    let mut a = vec![0.0; order];
    let mut square = vec![0.0; order * order];
    for _ in 0..6 {
        square.fill(0.0);
        let mut right = vec![0.0; order];
        for (y, shapes) in signals.iter().zip(&shapes) {
            for e in edges.windows(2) {
                let left = |k: usize| y[k] + a.iter().zip(shapes).map(|(a, s)| a * s[k]).sum::<f64>();
                let power = (e[0]..e[1]).map(|k| left(k).powi(2)).sum::<f64>() / (e[1] - e[0]) as f64 + 0.1;
                for i in 0..order {
                    let s = &shapes[i][e[0]..e[1]];
                    right[i] -= s.iter().zip(&y[e[0]..e[1]]).map(|(a, b)| a * b).sum::<f64>() / power;
                    for j in 0..=i {
                        square[i * order + j] +=
                            s.iter().zip(&shapes[j][e[0]..e[1]]).map(|(a, b)| a * b).sum::<f64>() / power;
                    }
                }
            }
        }
        for i in 0..order {
            square[i * order + i] += 1e-6;
        }
        let Some(root) = cholesky(&square, order) else { return Vec::new() };
        a = solve(&root, &right);
    }
    let q: Vec<f64> = coefficients(&a).into_iter().map(|q| q.clamp(-8.0, 7.0)).collect();
    // how unsure the coefficients are: the fit's own part, and the encoder's rounding
    let Some(root) = cholesky(&square, order) else { return Vec::new() };
    let slope: Vec<Vec<f64>> = (0..order)
        .map(|i| {
            let mut b = a.clone();
            b[i] += 1e-4;
            coefficients(&b).iter().zip(&coefficients(&a)).map(|(x, y)| (x - y) / 1e-4).collect()
        })
        .collect();
    let mut unsure = vec![0.0; order * order];
    for i in 0..order {
        let mut one = vec![0.0; order];
        one[i] = 1.0;
        let column = solve(&root, &one);
        for r in 0..order {
            for c in 0..=r {
                unsure[r * order + c] += slope[i][r] * (0..order).map(|j| column[j] * slope[j][c]).sum::<f64>();
            }
        }
    }
    for i in 0..order {
        unsure[i * order + i] += ROUNDING;
    }
    let Some(root) = cholesky(&unsure, order) else { return Vec::new() };
    // the distance's own square: the inverse
    let mut square = vec![0.0; order * order];
    for i in 0..order {
        let mut one = vec![0.0; order];
        one[i] = 1.0;
        for (j, v) in solve(&root, &one).into_iter().enumerate() {
            square[j * order + i] = v;
        }
    }
    let Some(root) = cholesky(&square, order) else { return Vec::new() };
    let mut found = std::collections::BinaryHeap::new();
    walk(&root, &q, order, 0.0, &mut vec![0; order], &mut found, &mut (60 * NEAREST));
    found
        .into_sorted_vec()
        .into_iter()
        .map(|p| {
            let n = p.at.iter().rposition(|q| *q != 0).map_or(0, |n| n + 1);
            Filter { down, coefs: p.at[..n].to_vec() }
        })
        .collect()
}

struct Point {
    distance: f64,
    at: Vec<i32>,
}

impl PartialEq for Point {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for Point {}
impl PartialOrd for Point {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Point {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.distance.total_cmp(&other.distance)
    }
}

/// Collects the whole-numbered points nearest to `q`, where the distance is
/// |L turned * (point - q)|^2, one coordinate after the other from the last.
fn walk(
    l: &[f64],
    q: &[f64],
    left: usize,
    so_far: f64,
    at: &mut Vec<i32>,
    found: &mut std::collections::BinaryHeap<Point>,
    budget: &mut usize,
) {
    if left == 0 {
        found.push(Point { distance: so_far, at: at.clone() });
        if found.len() > NEAREST {
            found.pop();
        }
        return;
    }
    let (n, i) = (q.len(), left - 1);
    let shift: f64 = (i + 1..n).map(|j| l[j * n + i] * (at[j] as f64 - q[j])).sum::<f64>() / l[i * n + i];
    let middle = q[i] - shift;
    let first = middle.round();
    let side = if middle >= first { 1.0 } else { -1.0 };
    for turn in 0..32 {
        // the nearest, then in turns on both sides
        let v = first + side * if turn % 2 == 1 { (turn / 2 + 1) as f64 } else { -((turn / 2) as f64) };
        let distance = so_far + (l[i * n + i] * (v - middle)).powi(2);
        let far = found.len() == NEAREST && found.peek().is_some_and(|p| distance >= p.distance);
        if far || *budget == 0 {
            break;
        }
        if (-8.0..=7.0).contains(&v) {
            *budget -= 1;
            at[i] = v as i32;
            walk(l, q, i, distance, at, found, budget);
        }
    }
    at[i] = 0;
}

fn bits(x: &[f64], noise: f64) -> f64 {
    match fit(x, noise) {
        Fit::Step { bits, .. } => bits,
        _ => 0.0,
    }
}

/// How many of the bands of `x` show AAC's steps in both channels (or the middle and side).
fn shown(x: &[Vec<f64>], edges: &[usize], noise: f64) -> usize {
    let half = noise / 2f64.sqrt();
    let sure = |x: &[f64], noise: f64| match fit(x, noise) {
        Fit::Zero => true,
        Fit::Step { bits, .. } => bits > SHOWN_BITS,
        Fit::No => false,
    };
    edges
        .windows(2)
        .map(|e| {
            let own = x.iter().filter(|x| sure(&x[e[0]..e[1]], noise)).count();
            if x.len() < 2 || own == 2 {
                return own;
            }
            let mix = |s: f64| -> Vec<f64> { (e[0]..e[1]).map(|k| (x[0][k] + s * x[1][k]) / 2.0).collect() };
            own.max(sure(&mix(1.0), half) as usize + sure(&mix(-1.0), half) as usize)
        })
        .sum()
}

/// Tries the filters near the best guesses one by one.
pub fn search(y: &[Vec<f64>], edges: &[usize], order: usize, noise: f64) -> Option<(usize, Vec<Option<Filter>>)> {
    let half = noise / 2f64.sqrt();
    let mix = |x: &[Vec<f64>], s: f64| -> Vec<f64> { x[0].iter().zip(&x[1]).map(|(a, b)| (a + s * b) / 2.0).collect() };
    // the loudest of the long bands
    let mut tests: Vec<(usize, usize)> = edges.windows(2).map(|e| (e[0], e[1])).filter(|e| e.0 >= order).collect();
    let loud = |e: &(usize, usize)| y.iter().flat_map(|y| &y[e.0..e.1]).map(|v| v * v).sum::<f64>();
    tests.sort_by(|a, b| (b.1 - b.0).cmp(&(a.1 - a.0)).then(loud(b).total_cmp(&loud(a))));
    tests.truncate(TEST_BANDS);
    let part = |f: &[f64], y: &[f64], e: (usize, usize), down: bool| -> Vec<f64> {
        (e.0..e.1)
            .map(|k| {
                y[k] + f
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        let at = if down { Some(k + i + 1) } else { k.checked_sub(i + 1) };
                        a * at.and_then(|at| y.get(at)).unwrap_or(&0.0)
                    })
                    .sum::<f64>()
            })
            .collect()
    };
    let mut best: Option<(usize, Vec<Option<Filter>>)> = None;
    let mut keep = |filters: Vec<Option<Filter>>| -> bool {
        let x: Vec<Vec<f64>> =
            y.iter().zip(&filters).map(|(y, f)| f.as_ref().map_or_else(|| y.clone(), |f| f.undo(y))).collect();
        let n = shown(&x, edges, noise);
        if n > best.as_ref().map_or(0, |b| b.0) {
            best = Some((n, filters));
        }
        n * 10 > y.len() * (edges.len() - 1) * 7
    };
    for down in [false, true] {
        let each: Vec<Vec<Filter>> = y.iter().map(|y| near(std::slice::from_ref(y), edges, order, down)).collect();
        if y.len() == 2 {
            let ms = [mix(y, 1.0), mix(y, -1.0)];
            for f in near(&ms, edges, order, down) {
                let a = weights(&f.coefs);
                let hit = tests.iter().any(|e| ms.iter().any(|m| bits(&part(&a, m, *e, down), half) > TEST_BITS));
                if hit && keep(vec![Some(f.clone()), Some(f)]) {
                    return best;
                }
            }
        }
        // each channel by itself, and then the other one with it
        let mut own: Vec<Option<Filter>> = vec![None; y.len()];
        for (c, near) in each.iter().enumerate() {
            let mut most = 0;
            for f in near {
                let a = weights(&f.coefs);
                if tests.iter().any(|e| bits(&part(&a, &y[c], *e, down), noise) > TEST_BITS) {
                    let n = shown(&[f.undo(&y[c])], edges, noise);
                    if n > most {
                        most = n;
                        own[c] = Some(f.clone());
                    }
                }
            }
        }
        if own.iter().any(|f| f.is_some()) && keep(own.clone()) {
            return best;
        }
        if y.len() == 2 {
            for c in 0..2 {
                let Some(first) = &own[c] else { continue };
                if let Some((_, f)) = other(y, edges, order, noise, c, Some(first), down) {
                    let mut both = vec![Some(first.clone()), f];
                    if c == 1 {
                        both.swap(0, 1);
                    }
                    if keep(both) {
                        return best;
                    }
                }
                let x = first.undo(&y[c]);
                for f in &each[1 - c] {
                    let a = weights(&f.coefs);
                    let hit = tests.iter().any(|e| {
                        let o = part(&a, &y[1 - c], *e, down);
                        let m: Vec<f64> = x[e.0..e.1].iter().zip(&o).map(|(a, b)| (a + b) / 2.0).collect();
                        bits(&m, half) > TEST_BITS
                    });
                    if hit {
                        let mut both = vec![Some(first.clone()), Some(f.clone())];
                        if c == 1 {
                            both.swap(0, 1);
                        }
                        if keep(both) {
                            return best;
                        }
                    }
                }
            }
        }
    }
    best
}
