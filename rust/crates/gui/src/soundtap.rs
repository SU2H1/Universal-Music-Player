//! 2.56: the sound that is heard now, for the add-ons that show it (`sound_now`,
//! `realhires::addonreach::Heard`).  The decoder works about two seconds ahead of what is heard,
//! so its samples are kept here for a while, as they are before the equalizer and the volume, and
//! looked up by the second that is heard.  Nothing is kept until an add-on asks, nor once none
//! has asked for `ASKED`; the samples themselves are never changed, so bit-perfect stays.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const ASKED: Duration = Duration::from_secs(5);
/// How much is kept: what was decoded ahead, and what was heard last.
const KEPT_SECONDS: f64 = 4.0;

struct Block {
    path: String,
    /// the second of the song it begins at
    at: f64,
    rate: u32,
    /// left, right, left…
    samples: Vec<f32>,
}

impl Block {
    fn seconds(&self) -> f64 {
        self.samples.len() as f64 / 2.0 / self.rate.max(1) as f64
    }
}

#[derive(Default)]
struct Kept {
    asked: Option<Instant>,
    blocks: VecDeque<Block>,
}

#[derive(Default)]
pub struct SoundTap(Mutex<Kept>);

impl SoundTap {
    /// Samples on their way to the output.
    pub fn keep(&self, path: &str, at: f64, rate: u32, samples: &[f32]) {
        let Ok(mut k) = self.0.lock() else { return };
        if !k.asked.is_some_and(|t| t.elapsed() < ASKED) {
            k.blocks.clear();
            return;
        }
        k.blocks.push_back(Block { path: path.to_string(), at, rate, samples: samples.to_vec() });
        let mut long: f64 = k.blocks.iter().map(Block::seconds).sum();
        while long > KEPT_SECONDS {
            long -= k.blocks.pop_front().map_or(long, |b| b.seconds());
        }
    }

    /// The `frames` frames before second `now` of the song, and their rate (None: not kept).
    pub fn last(&self, path: &str, now: f64, frames: usize) -> Option<(u32, Vec<f32>)> {
        let mut k = self.0.lock().ok()?;
        k.asked = Some(Instant::now());
        // (the newest first: after a jump back the same second is there twice)
        let i = k.blocks.iter().rposition(|b| b.path == path && b.at <= now && now < b.at + b.seconds() + 0.02)?;
        let rate = k.blocks[i].rate;
        let end = (((now - k.blocks[i].at) * rate as f64) as usize * 2).min(k.blocks[i].samples.len());
        let mut parts = vec![&k.blocks[i].samples[..end]];
        let mut have = end;
        let mut from = i;
        while have < frames * 2 && from > 0 {
            let (b, after) = (&k.blocks[from - 1], &k.blocks[from]);
            if b.path != path || b.rate != rate || (b.at + b.seconds() - after.at).abs() > 0.01 {
                break;
            }
            parts.push(&b.samples);
            have += b.samples.len();
            from -= 1;
        }
        parts.reverse();
        let all = parts.concat();
        Some((rate, all[all.len().saturating_sub(frames * 2)..].to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_samples_before_the_second_heard_are_found() {
        let tap = SoundTap::default();
        // half a second a block, each sample its own frame's number
        let block = |k: usize| (0..500).flat_map(|i| [(k * 500 + i) as f32, 0.0]).collect::<Vec<f32>>();
        tap.keep("a", 0.0, 1000, &block(0));
        assert!(tap.last("a", 0.2, 10).is_none(), "nothing is kept until it is asked for");
        for k in 0..12 {
            tap.keep("a", k as f64 * 0.5, 1000, &block(k));
        }
        let frames = |path: &str, now: f64, n: usize| tap.last(path, now, n).map(|(_, s)| s.chunks(2).map(|f| f[0] as usize).collect::<Vec<_>>());
        assert_eq!(frames("a", 4.25, 3), Some(vec![4247, 4248, 4249]));
        assert_eq!(frames("a", 4.001, 3), Some(vec![3998, 3999, 4000]), "over two blocks");
        assert_eq!(frames("a", 1.0, 3), None, "too long ago");
        assert_eq!(frames("b", 4.25, 3), None);
        // after a jump the song goes on elsewhere, and nothing of before it is mixed in
        tap.keep("a", 0.0, 1000, &block(0));
        assert_eq!(frames("a", 0.002, 3), Some(vec![0, 1]));
    }
}
