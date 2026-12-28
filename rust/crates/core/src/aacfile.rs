//! A lossless song that was made from AAC turned back into an AAC file (2.63.0; the user's
//! wish: "If they are, let's have app convert to original format").
//!
//! `restore()` reads the song twice: once to find how every frame's window looks, once to read
//! the values that AAC stored back out of the samples (`aacback`) and write them as AAC frames.
//! The new .m4a then gets the song's tags and picture, and is decoded and compared with the
//! song before `fix` puts it in the song's place.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::aacback::{looks, most_bands, Back, Look};
use crate::aacsource::{sample, AacSource, FRAME, WINDOW};
use crate::fix::run_parallel;
use crate::probe::PcmReader;
use crate::pyfmt::{f, pct};
use crate::{convert, covers, tagchunks, tagedit, tagformat};

/// The song and what the Quality Check found in it.
#[derive(Clone, Debug)]
pub struct Song<'a> {
    pub path: &'a str,
    pub rate: u32,
    pub channels: u32,
    /// The bits its samples use.
    pub bits: u32,
    pub aac: AacSource,
}

/// How well it went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Restored {
    /// Share of the values whose stored form was read back.
    pub found: f64,
    /// Share of the samples that are the song's own to the last bit (None: a song of more than
    /// 16 bits, where decoders differ in the last ones).
    pub same: Option<f64>,
    /// The largest difference (root mean square) in 1,024 samples, in 16-bit steps.
    pub worst: f64,
}

impl Restored {
    /// What the user reads of it.
    pub fn sentence(&self) -> String {
        // (in 16-bit steps, against a full scale of 32,768)
        let off = 20.0 * (self.worst.max(0.1) / 32768.0).log10();
        let same = match self.same {
            Some(s) => format!("{} of the samples are the same as before, and the others are", pct(s, 1)),
            None => "The samples are".into(),
        };
        format!(
            "It is AAC again, its original format: the values that AAC had stored were read back out of the samples, \
             so it was not encoded a second time. {same} off by {} dB at most.",
            f(off, 0)
        )
    }
}

/// With fewer of its values read back, the song was changed after AAC (a fade, an edit), or its
/// encoder put noise in the place of values: writing the rest would be a second encoding.
const LEAST_FOUND: f64 = 0.9;
/// The new file may differ from the song by this much at most (root mean square, in 16-bit
/// steps): in any 1,024 samples (-50 dB), and in the whole song.
const MOST_APART: f64 = 100.0;
const MOST_APART_ALL: f64 = 5.0;
/// Frames that a thread works on at a time, and how many such parts are read for each thread.
const PART: usize = 32;
const PARTS: usize = 4;

/// The songs being restored now, which share the computer's processors.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

struct Running;

impl Running {
    fn new() -> Self {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Running
    }

    /// One processor stays free for the rest of the app.
    fn threads(&self) -> usize {
        let all = std::thread::available_parallelism().map_or(1, |n| n.get());
        (all.saturating_sub(1) / RUNNING.load(Ordering::SeqCst).max(1)).max(1)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Silence before the song in an AAC file: two frames, and as many samples as the frame grid is
/// away from the song's start (2,112 together for Apple's encoder).
fn priming(offset: usize) -> usize {
    (FRAME - offset % FRAME) % FRAME + 2 * FRAME
}

/// A song's samples, frame after frame.
struct Frames {
    reader: PcmReader,
    /// Every channel's samples from the next frame's start on.
    kept: Vec<Vec<f64>>,
    ended: bool,
    /// Samples of each channel read so far.
    len: usize,
}

impl Frames {
    fn open(song: &Song) -> Result<Self, String> {
        let reader = PcmReader::open(song.path, song.channels, 1 << 16, None).map_err(|e| e.to_string())?;
        let kept = vec![vec![0.0; priming(song.aac.offset)]; song.channels as usize];
        Ok(Frames { reader, kept, ended: false, len: 0 })
    }

    /// The samples of the next `most` frames (fewer at the end, then 0) and how many they are.
    fn next(&mut self, most: usize) -> Result<(Vec<Vec<f64>>, usize), String> {
        while !self.ended && self.kept[0].len() < (most + 1) * FRAME {
            match self.reader.next_block().map_err(|e| e.to_string())? {
                Some(block) => {
                    for one in block.chunks_exact(self.kept.len()) {
                        for (k, v) in self.kept.iter_mut().zip(one) {
                            k.push(sample(*v));
                        }
                    }
                    self.len += block.len() / self.kept.len();
                }
                None => self.ended = true,
            }
        }
        let count = most.min(if self.ended { self.kept[0].len().div_ceil(FRAME) } else { most });
        let part = self.kept.iter_mut().map(|k| {
            let mut x = k[..k.len().min((count + 1) * FRAME)].to_vec();
            x.resize((count + 1) * FRAME, 0.0);
            k.drain(..k.len().min(count * FRAME));
            x
        });
        Ok((part.collect(), count))
    }
}

/// Every channel's samples of frame `i` in `x`.
fn window(x: &[Vec<f64>], i: usize) -> Vec<Vec<f64>> {
    x.iter().map(|c| c[i * FRAME..i * FRAME + WINDOW].to_vec()).collect()
}

/// Runs `work` (its reader, the samples, the frames of them to work on, the number of the first
/// one in the song) over the song on several threads, as long as `go_on` says so.  Returns all
/// it gave, in order, and the song's length in samples.
fn over_frames<T: Send>(
    song: &Song,
    running: &Running,
    go_on: impl Fn() -> bool + Sync,
    work: impl Fn(&mut Back, &[Vec<f64>], std::ops::Range<usize>, usize) -> Vec<T> + Sync,
) -> Result<(Vec<T>, usize), String> {
    let mut frames = Frames::open(song)?;
    let (mut all, mut read) = (Vec::new(), 0);
    let backs: Mutex<Vec<Back>> = Mutex::new(Vec::new());
    loop {
        let threads = running.threads();
        let (x, count) = frames.next(threads * PARTS * PART)?;
        if count == 0 || !go_on() {
            return Ok((all, frames.len));
        }
        let parts: Vec<std::ops::Range<usize>> = (0..count).step_by(PART).map(|a| a..(a + PART).min(count)).collect();
        let before = read;
        read += count;
        let done = run_parallel(&parts, threads, |part| {
            if !go_on() {
                return Vec::new();
            }
            let own = backs.lock().unwrap_or_else(|e| e.into_inner()).pop();
            let mut back = own.unwrap_or_else(|| Back::new(song.channels as usize, song.bits, song.aac.top));
            let got = work(&mut back, &x, part.clone(), before + part.start);
            backs.lock().unwrap_or_else(|e| e.into_inner()).push(back);
            got
        });
        all.extend(done.into_iter().flatten());
    }
}

/// Makes the AAC file `output` (.m4a, written over) of the song.  An error is a full sentence.
pub fn restore(song: &Song, output: &str) -> Result<Restored, String> {
    let running = Running::new();
    let (evidence, _) =
        over_frames(song, &running, || true, |back, x, part, _| back.look_at(part.map(|i| window(x, i))))?;
    let looks: Vec<Look> = looks(&evidence);
    // (it stops once too many are missing for the whole song)
    let all: usize = looks.iter().map(|l| most_bands(*l) * song.channels as usize).sum();
    let missing = AtomicUsize::new(0);
    let enough = || (missing.load(Ordering::Relaxed) as f64) <= (1.0 - LEAST_FOUND) * all as f64;
    let (frames, len) = over_frames(song, &running, enough, |back, x, part, first| {
        let write = |i: usize| {
            let frame = back.write(&window(x, i), looks[first + i - part.start]);
            missing.fetch_add(frame.bands - frame.found, Ordering::Relaxed);
            frame
        };
        part.clone().map(write).collect()
    })?;
    drop(running);
    let (bands, found) = frames.iter().fold((0, 0), |n, frame| (n.0 + frame.bands, n.1 + frame.found));
    let found = found as f64 / bands.max(1) as f64;
    if !enough() || found < LEAST_FOUND {
        return Err(format!(
            "Less than {} of the values that AAC had stored could be read back, so it cannot become AAC again without \
             being encoded a second time. It was left as it is.",
            pct(LEAST_FOUND, 0)
        ));
    }
    let bytes: Vec<&[u8]> = frames.iter().map(|frame| &frame.bytes[..]).collect();
    let file = m4a(&bytes, song.rate, song.channels as usize, priming(song.aac.offset), len);
    drop(frames);
    std::fs::write(output, with_tags(file, song.path)?)
        .map_err(|e| format!("The AAC file could not be written: {e}."))?;
    let (same, worst) = compare(song, output, len)?;
    Ok(Restored { found, same, worst })
}

/// Compares the new file with the song: (share of the samples that are the same, the largest
/// difference in 1,024 samples).
fn compare(song: &Song, output: &str, len: usize) -> Result<(Option<f64>, f64), String> {
    let open = |path: &str| PcmReader::open(path, song.channels, 1 << 16, None).map_err(|e| e.to_string());
    let (mut old, mut new) = (open(song.path)?, open(output)?);
    let channels = song.channels as usize;
    let (mut a, mut b): (Vec<i32>, Vec<i32>) = (vec![], vec![]);
    let (mut same, mut count, mut total, mut worst, mut worst_at) = (0usize, 0usize, 0.0f64, 0.0f64, 0usize);
    let short = || Err("The new AAC file is shorter than the song, so the song was left as it is.".to_string());
    loop {
        for (kept, reader) in [(&mut a, &mut old), (&mut b, &mut new)] {
            if let Some(block) = reader.next_block().map_err(|e| e.to_string())? {
                kept.extend_from_slice(&block);
            }
        }
        // (the AAC file ends with a whole frame)
        let blocks = a.len().min(b.len()) / (FRAME * channels);
        let n = blocks * FRAME * channels;
        if n == 0 {
            if !a.is_empty() && b.len() < a.len() {
                return short();
            }
            break;
        }
        for (x, y) in a[..n].chunks_exact(FRAME * channels).zip(b[..n].chunks_exact(FRAME * channels)) {
            let mut sum = 0.0;
            for (x, y) in x.iter().zip(y) {
                same += (sample(*x) == sample(*y).round().min(32767.0)) as usize;
                sum += (sample(*x) - sample(*y)).powi(2);
            }
            total += sum;
            let off = (sum / (FRAME * channels) as f64).sqrt();
            if off > worst {
                (worst, worst_at) = (off, count / channels);
            }
            count += FRAME * channels;
        }
        a.drain(..n);
        b.drain(..n);
    }
    if count / channels + FRAME < len {
        return short();
    }
    let all = (total / count.max(1) as f64).sqrt();
    if worst > MOST_APART || all > MOST_APART_ALL {
        let at = worst_at as f64 / song.rate as f64;
        return Err(format!(
            "The new AAC file does not sound the same (at {}:{:0>4}), so the song was left as it is.",
            at as u64 / 60,
            f(at % 60.0, 1)
        ));
    }
    Ok(((song.bits <= 16).then(|| same as f64 / count.max(1) as f64), worst))
}

/// The names of tags that hold lyrics (in capitals), and those that only tell how the old file
/// was made.
const LYRICS: [&str; 4] = ["LYRICS", "UNSYNCEDLYRICS", "UNSYNCED LYRICS", "SYNCEDLYRICS"];
const OF_THE_FILE: [&str; 4] = ["ENCODER", "ENCODER_OPTIONS", "ENCODERSETTINGS", "ENCODER SETTINGS"];

/// The .m4a file with every tag and the picture of the song at `path`.
fn with_tags(file: Vec<u8>, path: &str) -> Result<Vec<u8>, String> {
    let lost = |e: tagedit::TagError| format!("The song's tags could not be written into the AAC file: {e}");
    let info = crate::probe::probe(path).map_err(|e| e.to_string())?;
    let mut changes = convert::tag_changes(&info);
    let raw = tagformat::raw_tags(path)?;
    let comment = tagedit::read_comment(path);
    if !comment.is_empty() {
        changes.push((tagedit::COMMENT.into(), comment));
    }
    let name = |k: &str| k.trim().to_uppercase();
    let lyrics = LYRICS
        .iter()
        .find_map(|l| raw.iter().find(|(k, v)| name(k) == *l && !v.trim().is_empty()))
        .map(|(_, v)| v.as_str());
    let mut others: Vec<(String, String)> = Vec::new();
    for (k, v) in &raw {
        let upper = name(k);
        // (a second name of the same thing with another value, as YEAR beside DATE, stays too)
        let written = LYRICS.contains(&&upper[..])
            || changes.iter().any(|(f, w)| crate::probe::is_tag_name(f, k) && *w == tagedit::clean_value(v))
            || tagedit::is_comment_key(k);
        if !written && !OF_THE_FILE.contains(&&upper[..]) && !others.iter().any(|(o, _)| name(o) == upper) {
            others.push((k.trim().to_string(), v.clone()));
        }
    }
    let mut file = tagchunks::mp4_with_all(&file, &changes, lyrics, &others).map_err(lost)?;
    if let Some(c) = covers::cover_source(&[path.to_string()]).filter(|c| c.kind == "embedded") {
        let picture =
            if matches!(c.format, "JPEG" | "PNG") { c.data } else { covers::convert_picture(&c.data, "JPEG", 0)? };
        file = tagchunks::mp4_with_cover(&file, Some(&picture)).map_err(lost)?.0;
    }
    Ok(file)
}

// -------------------------------------------------------------------- MP4 ---

fn atom(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let n = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut o = Vec::with_capacity(n);
    o.extend((n as u32).to_be_bytes());
    o.extend(name);
    for p in parts {
        o.extend(*p);
    }
    o
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// An .m4a file of `frames` (AAC, 1,024 samples each) whose song starts after `skip` samples
/// and is `len` samples long.
fn m4a(frames: &[&[u8]], rate: u32, channels: usize, skip: usize, len: usize) -> Vec<u8> {
    let data: usize = frames.iter().map(|f| f.len()).sum();
    let largest = frames.iter().map(|f| f.len()).max().unwrap_or(0) as u32;
    let total = (frames.len() * FRAME) as u32;
    let average = (data as f64 * 8.0 * rate as f64 / total.max(1) as f64) as u32;
    let most = (largest as f64 * 8.0 * rate as f64 / FRAME as f64) as u32;
    let matrix = words(&[0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000]);
    let index: u8 = match rate {
        48000 => 3,
        _ => 4,
    };
    let config = [2 << 3 | index >> 1, (index & 1) << 7 | (channels as u8) << 3];
    let mut es = vec![0u8, 0, 0, 0, 3, 25, 0, 0, 0, 4, 17, 0x40, 0x15];
    es.extend(&largest.max(768 * channels as u32).to_be_bytes()[1..]);
    es.extend(words(&[most, average]));
    es.extend([5, 2, config[0], config[1], 6, 1, 2]);
    let mut entry = vec![0, 0, 0, 0, 0, 0, 0, 1];
    entry.extend(words(&[0, 0, (channels as u32) << 16 | 16, 0, rate << 16]));
    let mp4a = atom(b"mp4a", &[&entry, &atom(b"esds", &[&es])]);
    let sizes: Vec<u32> = frames.iter().map(|f| f.len() as u32).collect();
    let head = |at: u32| {
        // every frame in one chunk
        let table = atom(
            b"stbl",
            &[
                &atom(b"stsd", &[&words(&[0, 1]), &mp4a]),
                &atom(b"stts", &[&words(&[0, 1, frames.len() as u32, FRAME as u32])]),
                &atom(b"stsc", &[&words(&[0, 1, 1, frames.len() as u32, 1])]),
                &atom(b"stsz", &[&words(&[0, 0, frames.len() as u32]), &words(&sizes)]),
                &atom(b"stco", &[&words(&[0, 1, at])]),
            ],
        );
        let media = atom(
            b"mdia",
            &[
                &atom(b"mdhd", &[&words(&[0, 0, 0, rate, total, 0x55c4_0000])]),
                &atom(b"hdlr", &[&words(&[0, 0]), b"soun", &words(&[0, 0, 0]), &[0]]),
                &atom(
                    b"minf",
                    &[
                        &atom(b"smhd", &[&words(&[0, 0])]),
                        &atom(b"dinf", &[&atom(b"dref", &[&words(&[0, 1]), &atom(b"url ", &[&words(&[1])])])]),
                        &table,
                    ],
                ),
            ],
        );
        let track = atom(
            b"trak",
            &[
                &atom(b"tkhd", &[&words(&[7, 0, 0, 1, 0, len as u32, 0, 0, 0, 0x0100_0000]), &matrix, &words(&[0, 0])]),
                &atom(b"edts", &[&atom(b"elst", &[&words(&[0, 1, len as u32, skip as u32, 0x10000])])]),
                &media,
            ],
        );
        let movie = atom(
            b"mvhd",
            &[
                &words(&[0, 0, 0, rate, len as u32, 0x10000, 0x0100_0000, 0, 0]),
                &matrix,
                &words(&[0, 0, 0, 0, 0, 0, 2]),
            ],
        );
        atom(b"moov", &[&movie, &track])
    };
    let kind = atom(b"ftyp", &[b"M4A ", &[0, 0, 2, 0], b"M4A mp42isom"]);
    let at = kind.len() + head(0).len() + 8;
    let mut o = Vec::with_capacity(at + data);
    o.extend(kind);
    o.extend(head(at as u32));
    o.extend(((data + 8) as u32).to_be_bytes());
    o.extend(b"mdat");
    for f in frames {
        o.extend(*f);
    }
    o
}
